# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/).

## [Unreleased]

### Added
- Background remover and pixel-art filter (T-16, #21, [ADR 0024](docs/adr/0024-background-removal-and-pixel-art.md)), two tools, fully in the browser, in workers.
  **Remove image background** cuts the subject out of a picture and saves a transparent PNG (no metadata), with soft or sharp edges, a progress bar with the
  phases and the bytes of the download, and cancel. The model is **U²-Netp** (Apache-2.0 weights and code, 4.6 MB) on **ONNX Runtime Web** 1.31.1 (MIT,
  WebAssembly, one thread, no cross-origin isolation needed); both files are fetched by the worker from the app's own address at the first cut only (19.4 MB,
  7.7 MiB gzip, said on the page), kept by the offline service worker afterwards (a second cut works without a network: end-to-end spec with the server
  stopped), and registered with source, version and SHA-256 in `docs/THIRD-PARTY-ASSETS.md`, pinned by a test. BiRefNet-lite was measured and does not run in the
  single-thread runtime (`std::bad_alloc` at 3.9 GiB), so its opt-in is a follow-up (#298); the spike (generated, licence-clean test set, IoU 0.996 on clean
  shapes, 1.4 s a picture) is in the ADR. **Pixel art filter**: the picture becomes a grid of 2 to 512 cells across (average colour of each cell), the
  colours are limited by median cut (2 to 256), with ordered (Bayer) or Floyd-Steinberg dithering, and saved at 1 to 16 pixels a cell or the original size; no
  random numbers, so the same picture and settings give the same file byte for byte (property tests, and the end-to-end spec downloads it twice). Budgets
  23 + 7904 KiB and 26 + 7 KiB (shell unchanged); `onnxruntime-web` (MIT) is a new dependency, its `protobufjs` install script stays off. (#301)
- PDF compressor (T-13, #18, [ADR 0022](docs/adr/0022-pdf-compress.md)), fully in the browser, in a worker: the pictures of a PDF are shrunk to the
  resolution they are drawn at and saved again as JPEG with the browser's own encoder, objects nothing reaches any more are dropped and the file is
  written with object streams; pages, text, fonts, links and bookmarks are not touched. Three presets (low 220 dpi, medium 150 dpi, high 100 dpi); a
  new picture is taken only if it is clearly smaller and above a PSNR floor of the preset, otherwise the old one stays. JPEG pictures and raw Flate
  pictures (with PNG or TIFF predictor) in grey, RGB and ICC colour are read; CCITT, JBIG2, JPEG 2000, indexed and CMYK pictures stay as they are and the page
  says so. The scan-heavy test file of the spike gets 71 % (low), 86 % (medium) and 94 % (high) smaller, in under a second, with a picture PSNR of 38, 34 and
  30 dB; the test set, qpdf and Ghostscript WASM were measured and are in the ADR (qpdf adds under one point, Ghostscript is AGPL, 10.7 MiB gzip and rewrote fonts: neither is
  shipped). No new file to download (budget 22 + 179 KiB, shell unchanged); `jpeg-js` (BSD-3-Clause) is a development dependency for the tests. `removeUnreachable` moved to
  `src/pdf/graph.ts` and is shared with the metadata tool. (#292)
- API tokens, part 1 (A-08, #38): the building blocks and the storage. The secret format (`sct_` and 64 hex digits, a visible
  12-character prefix, never in `Debug`), token names and expiry timestamps, the token resource shape, the grant rule (a token issues only
  a subset of its own scopes and never outlives itself; an admin scope needs an expiry within the new `tokens` settings group's maximum,
  default 90 days), `Requirement::Issue` (a fresh step-up for a session, the scope for a token), a per-token pace; migration 0008
  (`api_tokens`: the SHA-256 of the secret, never the secret), create/update/rotate/revoke with preconditions and dry runs, a lookup
  without a cache that records the last use at most once a minute, the purge of expired tokens, service accounts and the bootstrap token
  in the database. A new `api_token` fuzz target. The routes and the CLI follow in part 2. (#296)
- API tokens, part 2 (A-08, #38, [ADR 0023](docs/adr/0023-api-tokens.md)): `Authorization: Bearer` with an API token, looked up on every
  request (a revoked, rotated or expired token fails at once with 401, no fallback to the cookie) and paced per token (10 a second, 300 at
  once, then 429). Routes for the caller's tokens (`/api/v1/tokens`), every account's tokens (`/api/v1/admin/tokens`,
  `/api/v1/admin/users/{login}/tokens`; admins issue only service accounts' tokens), service accounts
  (`/api/v1/admin/service-accounts`) and the settings group `tokens`, all with ETag, If-Match, dry runs and problem details; the secret
  only in the answer that created or rotated it. Creating, changing and rotating need a fresh step-up from a session, a token passes with
  the scope and grants only what it has. The bootstrap token from `STUFFCLOUD_BOOTSTRAP_TOKEN_FILE` (`_LOGIN`, `_SCOPES`, `_DAYS`), stored
  hashed. Host commands `stuffcloud-app token ...` and `service-account ...` for every operation, with a parity test against the OpenAPI
  document. (#297)
- Image converter: convert, compress, strip metadata (T-15, #20, [ADR 0021](docs/adr/0021-image-convert-compress.md)), fully in the browser, in workers. PNG,
  JPEG, WebP, AVIF, GIF and BMP in; PNG, JPG, WebP and AVIF out, with a quality; the size before and after, the percentage, and a switch between the
  original, the result and a difference picture with the PSNR, for a real conversion of the picture being looked at; several pictures with a status
  each, a progress bar, cancel and one ZIP (up to 100 files). The browser's codecs are the default; two WebAssembly files are new and load only on
  first use: **AVIF output** (`@jsquash/avif` 2.1.1, libaom, 1.1 MiB gzip, up to 25 MP) and a **lossless PNG optimiser** (`@jsquash/oxipng` 2.3.0, 76 KiB gzip, on by
  default, up to 25 MP); MozJPEG and libwebp were measured and not added (rows in `THIRD-PARTY-ASSETS.md`). No metadata reaches a result: EXIF (GPS, camera, time),
  XMP, comments, IPTC and thumbnails cannot, because encoders get pixels only (the EXIF orientation is applied first), and what the browsers' own encoders
  add (Chromium's sRGB profile in JPEG and WebP, Firefox's private PNG chunk) is removed by a filter per format; colour profiles are not kept (saved as sRGB, and the
  page says so). The tests prove it with a parser that shares no code with the product (EXIF, GPS, XMP, ICC, IPTC, comments, text and time chunks, trailing
  data), on both sides of the boundary, in unit tests, properties and the e2e spec on real browser output. Budget 35 + 1189 KiB (shell unchanged). (#287)
- Second factor (A-05, #35, [ADR 0020](docs/adr/0020-second-factor-and-step-up.md)): TOTP (RFC 6238, HMAC-SHA1, 6 digits, 30 s, one step of drift, a code works once), enrolled in two steps (`POST /api/v1/account/totp` shows the secret and its `otpauth://` URI once; `POST /api/v1/account/totp/confirm` activates it, shows ten recovery codes once and ends the other sessions); recovery codes (80 random bits, stored hashed, single use, `POST /api/v1/account/recovery-codes` replaces the set); `GET /api/v1/account/second-factor` for the state. A right password for an account with a second factor answers `202` with a challenge, `POST /api/v1/auth/login/second-factor` completes the login; wrong codes are throttled with the password throttles. Step-up re-authentication is a requirement of the route (`Requirement::StepUp`, `403 step-up-required`, `POST /api/v1/auth/step-up`, fresh for 5 minutes after a login or a step-up, never for a token), used for managing the second factor and changing the password. Host commands `stuffcloud-app 2fa-status|2fa-reset <login>`. The crypto gate allows SHA-1 only for that HMAC at one reviewed call site. New dependencies `hmac` and `sha1` (RustCrypto). The web pages are #141. The TOTP secret is stored as text in the database (protect backups; encryption with #152). (#281)
- Image editor: resize, crop, rotate (T-14, #19, [ADR 0019](docs/adr/0019-image-editing.md)), fully in the browser, in workers, no new
  dependency. JPEG, PNG, WebP, GIF and BMP in (the kind is read from the bytes); turn by quarters, flip, crop (free, or 1:1, 4:3, 3:2,
  16:9; a frame over the preview and four number fields, so no drag is needed), resize in pixels (the proportions kept or not) or percent,
  and save as PNG, JPG or WebP (with a quality); several pictures take one setting (a ratio crop is centred on each) and come back as a ZIP.
  The browser decodes and saves; turning, cropping and the resize (area average down, Catmull-Rom up, opacity-weighted) are own code on
  an RGBA `Raster`, tested against reference implementations and properties. EXIF orientation is applied, metadata is not carried over,
  a JPG is laid on white. Limits: 50 MP and 16384 px per picture (also for the result, checked before decoding), 100 files, 128 MiB each,
  512 MiB together. The shared pieces move to `src/images/` (header reader, formats, limits, `Raster`, the browser codec), which the
  network scan and the mutation run now cover. 20 MP resized in 1.9 s (`docs/PERFORMANCE.md`); budget 38 + 6 KiB (the shell script budget 73 to 74 KiB and `pdf-to-images` 25 to 26 KiB by the documented rule, after kern 0.18.0). The crop frame and the geometry of the crop rectangle are kern's `SelectionFrame` and selection functions (kern#233): kern is bumped 0.17.1 to 0.18.0 for it (no **BREAKING** item; sha256 and sha512 of the tarball checked against the release notes and the `.sha256`/`.sha512` assets, one URL in `package.json`, one URL and `integrity` in the lockfile, [ADR 0014](docs/adr/0014-frontend-components-from-shared-design-kit.md) addendum); the frame is `decorative`, the number fields are the one keyboard route. (#275)
- Two PDF tools (T-12, #17, [ADR 0018](docs/adr/0018-pdf-password-and-metadata.md)), fully in the browser, in workers. **Protect PDF**
  adds a password (to open the file and/or an owner password) with AES-256 and optional rights (printing, copying, editing, comments
  and forms, page assembly), or removes a password the visitor knows; it runs qpdf 12.2 compiled to WebAssembly
  (`@neslinesli93/qpdf-wasm` 0.3.1: ISC wrapper, Apache-2.0 qpdf; new dependency, row in `THIRD-PARTY-ASSETS.md`), loaded from `/assets`
  when the tool opens, with a progress bar. A new file is read back before it is offered (AES-256 revision 6, asks for the password
  when one was set, the chosen rights, the owner password); removing a password also removes the restrictions (with the open password, the owner password or, for a file that
  opens without one, with none: qpdf's behaviour, ADR 0018 addendum 2026-12-08);
  AES-128, RC4 and AES-256 files can be unlocked; passwords are stored NFKC-normalised, at most 127 bytes, repeated in the form, never
  kept after the job; a missing owner password is replaced by a random one nobody knows. **PDF metadata** shows the information
  dictionary, the XMP block, private data and the file ID of a PDF, edits title, author, subject, keywords and the two program fields
  in place (the XMP block is rewritten to say the same; pages, bookmarks and forms stay) or strips all of it (every unreachable object
  goes too); it warns about digital signatures. The spike (qpdf, `@cantoo/pdf-lib`, an own handler) is in the ADR: the fork leaves
  the strings of an "encrypted" file in clear text and was rejected. Budgets 28 + 528 KiB and 23 + 204 KiB; the tools' own texts load with the tools, the shell script budget goes 74 to 75 KiB for their names and descriptions. Tests include pdf.js
  (and Poppler, where installed) as independent readers of every file the tools write, a check of the AES-256 user entry written from
  ISO 32000-2 with `node:crypto`, and end-to-end runs in Chromium and Firefox. (#255)
- Two PDF converters (T-11, #16, [ADR 0013](docs/adr/0013-pdf-tools.md) addendum), fully in the browser, in workers, no new
  dependency. **Images to PDF**: JPEG, PNG, WebP, GIF and BMP (the kind is read from the bytes, not the name), one image per page
  in the order of a reorderable list; page size A4, Letter or fitted to the image (at 72, 96, 150 or 300 dpi), orientation,
  margin 0 to 50 mm. A JPEG goes into the file without recompression and without its metadata (EXIF location and camera, thumbnail, XMP, IPTC, comments); the EXIF turn of a photo is applied for all eight orientations; other
  formats are decoded by the browser and stored as RGB with a soft mask for transparency. **PDF to images**: PNG, JPG (quality)
  or WebP, at 72 to 600 dpi, all pages or a page range, single files or one ZIP; a page too large for the memory guard is named
  with the highest resolution that fits, before anything is drawn. Image to PDF to image keeps the size at the chosen
  resolution (end-to-end test). Limits per job (also on all decoded pixels together and on what the images add to the file) are in the ADR; pdf.js skips images beyond 64 megapixels. File names drop bidi controls.
  The shell budget goes from 112 to 115 KiB (new catalogue texts) and `pdf-pages` from 23 to 24 KiB; the new tools have budgets
  of 22 + 176 KiB and 22 + 845 KiB (`docs/PERFORMANCE.md`). (#236)
- Season decoration in the web UI (#199, SPEC 12, [ADR 0016](docs/adr/0016-kern-is-the-design-source.md) addendum): after the
  first render the shell lazy-loads the season layer, which reads the `appearance` settings group (default `auto` when it
  cannot be read) and applies it with kern's `setSeason`; kern's `SeasonDecor` draws the backdrop and the strips under the
  header and above the footer, and kern's `ThemeToggle` puts the season button (dark only: no theme switch) into the header,
  with the switch that hides the decoration for this browser. Names and texts follow the app's language. The shell grows by
  2.2 KiB gzip (within the 112 KiB budget); the layer is its own 12.5 KiB chunk. The end-to-end privacy check lets the page's
  `fetch` of the setting through; `body` no longer paints its own background, so the backdrop shows. (#234)
- Settings group `appearance` (#199, SPEC 12): `GET`/`PUT`/`DELETE /api/v1/settings/appearance` with `season` = `auto`
  (the default), `off` or one of kern's 17 season set ids; the read is public (the web UI needs it before a login), writes
  need `admin:settings:write`; part of the bootstrap file. A web test keeps the OpenAPI enum equal to kern's `SEASON_SETS`.
  (#233)
- Offline use (T-25b, #190, [ADR 0017](docs/adr/0017-offline-service-worker.md)): a service worker at `/sw.js`, registered
  after `load` in production builds, precaches the shell (index page, its files, the home, tools and not-found pages, fonts,
  logo, mascots, stickers) into a cache named after the build, caches every tool a visitor opens (cache first for hashed
  `/assets/*`), answers navigations network first with the cached shell as the fallback, never touches `/api/` or another
  origin, deletes the caches of older builds on activate and takes over only after the new shell is complete. A Vite plugin
  emits it with the precache list and the build id. The end-to-end privacy check records the service worker's own
  requests (Chromium; Firefox does not report them) with three narrow, tested exemptions (`/sw.js`, the worker's fetch of
  `/`, the navigations it passes on), and a test-only leaking worker proves the check fails. Caddy serves `/sw.js`
  `no-cache` without the index fallback. Cache sizes in `docs/PERFORMANCE.md` (#214).
- Optional SMTP mailer (A-10, #40, [ADR 0015](docs/adr/0015-optional-mailer.md)): the settings group `smtp`
  (`GET`/`PUT`/`DELETE /api/v1/settings/smtp`, `admin:settings:read` to read; host, port, security `starttls`, `tls` or `none`,
  username, the password as a reference `{"ref": "STUFFCLOUD_SECRET_..."}` to deployment configuration, sender; part of the
  bootstrap file) and `GET /api/v1/features` (`{"mail": bool}`). With it an account asks for a password reset link itself:
  `POST /api/v1/auth/password-reset/request` answers `202` with no body for every login name or address, known or not (the
  work happens after the answer), throttled per client address, one link per account per 5 minutes and three an hour, never replacing an admin's valid link, never for an admin
  account, only to the stored address; without mail it is `409 mail-not-configured`. The mail is plain text in German or
  English (no HTML, image or tracking), built so no header or recipient can be injected, sent by the new crate `crates/mail`
  (`lettre`, TLS with rustls and ring, `STARTTLS` required where asked, system root certificates) from an in-memory queue with
  4 workers and retries after 15 s, 1, 5 and 15 minutes; logs and the counter `stuffcloud_mail_deliveries_total{result}` name no
  address, name, token or server text. The dev stack's Mailpit receives the mail (its bootstrap file sets up `smtp` and opens
  sign-up); the smoke test registers an account, asks for a reset mail, reads it in Mailpit and redeems the link. Fuzz target
  `smtp_settings`, property tests and a regression corpus of injections; the write-only SMTP password stays with #152. (#197)
- Performance budgets and a Lighthouse gate (T-25, #29, `docs/PERFORMANCE.md`): job `perf-budgets` in `ci.yml` (part of `build`)
  checks the gzip size of the shell (first-load JavaScript, CSS, fonts; `apps/web/perf-budgets.json`) and of every tool (its lazy
  code and what its workers can download; the `budget` of its manifest) against a production build made with the Vite manifest
  (`pnpm perf:build && pnpm check-budgets`), prints the exact bytes and fails with the files and the overshoot. Job `lighthouse`
  runs Lighthouse 13.6.0 on the shell of the production build, served like Caddy serves it, in the pinned Chromium: the median of
  five runs must reach 95 in performance, accessibility and best practices (`pnpm lighthouse`). The tool budgets are now measured
  gzip sizes plus 15 % instead of unchecked minified numbers. Lighthouse's `sentry` dependency (FSL-1.1-Apache-2.0) is removed
  from the graph with a pnpm override, so the license policy is unchanged. (#189)
- Mutation testing of the TypeScript logic of `web/` (#162, ADR 0007 addendum): [StrykerJS](https://stryker-mutator.io/) 10
  (Apache-2.0) mutates `apps/web/src/tools`, `apps/web/src/pdf` and `packages/tools/src` (`pnpm test:mutation`; tests, manifests and
  declaration files excluded, the generated code, catalogues and Svelte components not yet) and reruns only the Vitest tests that cover
  the mutated line (`coverageAnalysis: "perTest"`); `thresholds.break: 100` fails on any survivor. Job `web-mutants` in `ci.yml`
  (part of `build`; it never skips itself) mutates the scoped files a PR changes, with `--incremental`; `web-mutants-full` in
  `deep-tests.yml` (sharded, report artifacts) runs the whole scope on demand until the survivors listed in #162 are closed. Equivalent
  mutants carry `// Stryker disable next-line <mutator>: <reason>`. The tests that bound their run time scale their limit under
  Stryker (`timeBudget`). `packages/tools` has no surviving mutant (#181). (#180)
- No surviving mutant in the Markdown tool and the subnet calculator (#162): the sanitiser's policy is asserted a second time (every allowed
  tag and attribute, the removed ones, both sides of the link and picture patterns, Trusted Types, one purifier instance), the IPv6 reader
  and writer, masks, subnet counts and the merge of ranges are tested at every boundary, and guards that no input could reach were removed
  (`tests/worker-entry.ts` runs a tool's `worker.ts` as a worker). (#182)
- No surviving mutant in the UUID, timestamp and unit converter tools (#162): UUID v4 and v7 against written-down outputs, every ISO offset
  form and the first and last instant with a clock, the switch of the relative time at the average month and year, number formatting on both
  sides of 1e15 and 1e-6 (and a property test of the digit count), absolute zero, and the unit search against a plain-loop reference for
  every two-letter query; guards no input could reach were removed. (#184)
- No surviving mutant in the URL and lorem ipsum tools (#162): the start of every malformed percent escape, checked against a plain
  character-by-character reader on 4000 random texts in all three modes, the whole lorem vocabulary, the dedupe of repeated words and the
  position of the comma. (#186)
- No surviving mutant in the Base64 tool (#162): the encoder against Node's `Buffer` for every length and option, the line and column
  of every decoding error for all three kinds of line break, the data URI, the media type pattern, the file types a browser would run, the
  size limits at exactly the limit, and `worker.ts` run as a worker including the buffer that moves; padding and the alphabet in use no
  longer depend on a buffer size or a string label. (#188)
- No surviving mutant in the password generator and the JWT tool (#162): the entropy count against a brute-force count, the
  limits and character sets of the generator, and for JWT every way a key, a PEM block and the time claims can be wrong, keys that are
  imported as not extractable, and a signature check that fails inside WebCrypto; a key import now answers `{ key }` or `{ error }`
  instead of a boolean a later `catch` could mask. (#191)
- No surviving mutant in the cron tool (#162): the parser at the edge of every field (names, ranges, steps, the `L`, `W`, `#`
  and `?` forms of Quartz), the wording of descriptions for lists that mix values, ranges and steps in English and German, the days a
  schedule runs on at month ends and leap years, next runs across daylight saving changes and for zones with a quarter-hour offset,
  and the fallback list of time zones; equivalent mutants are marked in the source with a proof. The unused third unit form in German
  and three redundant checks (the size of a day-of-week star, the guard of `L-n`, `Asia/Kolkata` in the fallback list) are gone. (#230)
- No surviving mutant in the JSON, YAML and XML converter (#162): the exact shape of every error (a field that is absent is absent), the
  limits of input, values, depth, characters and result at exactly the limit, the notes of every direction, the YAML reader's options
  (always YAML 1.2 core, no anchors in the output), numbers that XML text stands for, line and column after every kind of line break, the
  offsets after comments, CDATA sections and instructions, references and the code points they may name, the syntax of attributes and
  of the document type, the paths and codes of write errors, the depth of the output, the cache of valid names, the message of every
  error that leaves a field out, and `worker.ts` run as a worker. Equivalent mutants are marked in the source with a proof; checks that
  changed nothing are gone (`isFormat`'s `typeof`, the `notes` that a YAML or XML read never has, the bounds checks of the XML
  reader's line counter and space skipper, a stack check that the root already implies, the number branch of both path writers). (#231)
- No surviving mutant in the text diff tool (#162): the exact length at which a changed line pair is no longer compared word by word,
  line ends of lines longer than one character, white space that counts and white space that does not, the words of a segment that is
  only white space, the folding of unchanged rows at both ends, and the time budgets (the whole comparison and one line pair) and what
  is shown when they run out, with the diff library wrapped so that a timeout needs no slow text; `worker.ts` is run as a worker.
  Checks that changed nothing are gone (the unused `DIFF_UNITS`, a boolean per row in `fold`, the empty-side branches of the replaced
  word view). (#232)
- No surviving mutant in the regular expression tool (#162): the explanation of every escape (hex, Unicode, code point, control letter,
  property, named back-reference, numbered back-reference) in the middle of a pattern and when it is cut off, the groups and
  look-behinds at the end of a pattern, named groups and modifier groups that are never closed, the edges of the v-mode class scan
  (`&&`, `--`, nesting, `\q`), the guard on the worker input, an empty match on U+FFFF, the message key of every explanation part and
  flag, and `worker.ts` run as a worker. Equivalent mutants are marked in the source with a proof; the `> 0` tests of `indexOf`
  results are now `!== -1`, and the branch for plain characters that only repeated the brace branch is gone. (#235)
- No surviving mutant in the SQL formatter (#162): what every rule of every dialect reads (comments, quoted names, strings and their
  escapes, dollar quotes, placeholders, numbers, temporary table names, prefixed strings), the keywords of every dialect in every
  case option, every clause, join and set operator, the words that stay on the line of `SELECT` (including after a comment), the
  spacing around brackets, calls, unary operators and `::`, `BETWEEN`, `CASE` and `AND`/`OR` breaks, comments in every position,
  what a `;` resets, the indent options, and the depth at which sub queries stop indenting. Equivalent mutants are marked in the
  source with a proof; checks that changed nothing are gone (a clause kind string that was only compared with `block`, the fixed
  `contentIndent`, the redundant `kind` and bound checks of the tokenizer and the layout, dead resets of the spacing state, the
  duplicate `ties` keyword, four call-like type names that are no keyword in any dialect). (#237)
- No surviving mutant in the colour tool (#162): both edges of every range the parser checks (`rgb`, `hsl`, `oklch`, `cmyk`, the
  alpha value), the shapes of a number (a leading dot, exponents, units in any case) and of a function call, the edges of the gamut and
  the lightness 0 and 1, the 32 steps of the chroma search (pinned by a colour on which a 33rd step would change a channel), the
  starting state of an entry, the message keys, `readPixels` asking for a 2D context that is read often, and the palette against a
  plain second reading of its rule on 4 200 random small images (every channel alone and in pairs). Equivalent mutants are marked in
  the source with a proof; checks that changed nothing are gone (the `-0` test of `formatNumber`, the `+` of the separator split,
  the `deg` test that `scaled` never reaches, the tie break of the median sort, `trim()` before `Number`, the start index of the
  box search). (#240)
- The colour parser no longer takes the property `constructor` of `Object` for a colour function: `constructor(1 2 3)` is now
  "unknown" like any other name, not a syntax error. (#240)
- No surviving mutant in the hash tool and the text tools (#162): a pasted checksum with a character that is not hexadecimal in front,
  pieces of a hash that end at a block boundary, a carriage return in every case style, runs of digits as one word, sentence starts
  (two spaces after the full stop, digits in front of the first letter), the counters on a space with a mark behind or in front of
  it, the lines and paragraphs of texts with white space only, the dedupe of lines that differ in inner white space or in the case of
  `ß`, the pad width of numbered lines, the transliteration of `ð`, `þ`, `ı` and `ħ`, letters with two accents, no match of a
  pattern, the guard on the worker input field by field, and `worker.ts` run as a worker. Equivalent mutants are marked in the source
  with a proof; checks that changed nothing are gone (the empty-block test of the SHA feed and the `< 2` shortcut of the integer root,
  the `^` alternative of the sentence start and its second anchored regex, the `+` of a white space split that is filtered anyway,
  `trim()` over lines that are already trimmed, the `typeof` in front of `includes` and `Number.isSafeInteger`). (#239)
- No surviving mutant in the JSON formatter (#162): the line and column of an offset that is on a line break, both edges of the
  control characters an error shows (U+009F, U+00A0, U+2029), a slash that starts no comment, a block comment that is closed by
  the `*/` of its own opening, every kind of line break that ends a line comment or continues a string, the full error of `NaN`,
  `Infinity` and their signed forms (what was found, what was expected), a number cut to 24 characters, exponents and hexadecimal
  numbers whole and only whole, a raw carriage return in a string, an unterminated string in strict mode, white space before a
  trailing comma and in empty brackets, what is expected where a key is missing, unquoted keys beyond ASCII, the `x` and `u`
  escapes, sorted keys against a stable reference (up to 400 keys with many equal ones), the properties `toValue` makes, the
  offsets of `pathAt` on a key and on both ends of a value, `valueAt` and `formatPath` for numbers, the path parser (an index of
  several digits, a bare name only at the start, a bracket that is not closed, a quoted name with escapes), the sentence of every
  expected token and feature, and an error that is not the reader's own, which is passed on. Equivalent mutants are marked in the
  source with a proof; checks that changed nothing are gone (the bounds tests in front of `charAt` and `peek`, whose empty
  answer fails the next test anyway, the first `skip` of the member loop, the anchors of the identifier and hexadecimal-digit
  patterns, the cut of a bad number in front of `slice`, the second check of an unquoted key, the early return of `pathAt`, the
  empty-escape test of the path parser, the options of `Intl.ListFormat` that are its defaults); the key sort now groups equal keys
  and sorts the distinct ones, so no comparison ever meets a tie. (#248)
- No surviving mutant in the shared PDF code `src/pdf` (#162): what `classify` makes of every kind of thrown value (a text, an
  object with a message, a symbol, a function named like the error), the page limit to the page (a file with exactly as many pages
  as allowed opens, one more does not), all 14 annotation types that are copied, every tie of a web link that is cut (`Parent`, `P`,
  `AA`), links whose action has no type or a type that is not a name, no `Annots` entry left when every annotation was dropped, odd
  rotations of the source (-90, 450) kept without a turn, the sentence of every bad request (page number, turn, a page behind the
  last, a missing source), the buffer a result is moved in (a whole buffer, a part, a shared buffer), the numbers of a split (white
  space, several digits, `1e1`, `0x10`, `+3` and `3.0` are no numbers), the position and range parsers, `isPdfInput` and
  `isThumbInput` for every shape, the calls on the thumbnail canvas, the session before it has a file and after `dispose`, a
  thumbnail job that says no, and every field of a ZIP archive byte by byte (little-endian, both headers, the end record, 65 535
  entries). Equivalent mutants are marked in the source with a proof; checks that changed nothing are gone (the `byteOffset` test
  of `ownBuffer`, the `undefined` case of the page count in `checkPart`, the message and name of an internal error that never
  leaves `buildPdfs`, the per-entry size test of `buildZip` that the test of the whole archive repeats with the same message, the
  `dash` flag of `parseRanges`, the initial fill of the thumbnail list). (#247)
- No surviving mutant in the user-agent parser (#162): every row of the crawler, library, browser and Android vendor tables is read
  with a version of several parts and once behind text that would let a rule without its anchor or version match (a crawler-like
  word in front, a library name after other text, a vendor name inside a model), the Gecko, WebKit and Blink rules (Gecko needs Firefox
  and no AppleWebKit, an iPhone string that says Chrome stays WebKit, Chrome without AppleWebKit is no Blink), the PlayStation version,
  the Nintendo systems, every spelling of ARM, the Android model (a two-letter locale, empty parts, the build marker, the SAMSUNG
  prefix, a line break after the marker), every Linux distribution as a desktop, Samsung TVs with and without the hyphen and a KaiOS
  phone. Equivalent mutants are marked in the source with a proof; checks that changed nothing are gone (the `undefined` half of the
  empty-version test, the `?? ''` and `trim()` of the Nintendo name, the empty-model test and `trim()` of the Android model).
  (#245)
- No surviving mutant in the MAC address tool (#162): where a dot, a group of four digits and a group of two meet (`aa.bb.cc.dd.ee.ff`
  is no address, `aabb-ccdd-eeff` is), an odd number of digits, the six styles, the dotted style for fewer than two bytes, every
  line ending, empty row and quoted field of a vendor CSV file, a header with padding and capitals, rows without the column, the lookup
  (longest assignment first with fall-through, locally administered addresses, the group bit, an entry without a name), the guard
  on the worker input, and `worker.ts` run as a worker (the test helper `talkToWorker` takes the number of messages to wait for).
  Equivalent mutants are marked in the source with a proof; checks that changed nothing are gone (the skip of the `LF` of a `CRLF`,
  which only starts an empty row, `field !== ''` next to `started`, the `?? ''` and `?? ':'` fallbacks that never apply, the
  `undefined` test of the registry of a lookup, the `-1` columns of a file without a header row). (#242)
- No surviving mutant in the QR code tool (#162): the exact text of the SVG (several rectangles and layers, fractions cut to three
  decimals), the shape of a colour, a scale of 1, a picture with an index the palette lacks, a PNG palette of 1 and of 256 colours, the
  limit on the text (4000 digits at level L fit, 4001 do not) and the level that is asked for (not a stronger one that would fit), the
  pixels per module of the picture the scan reader gets, the lists of payload kinds, Wi-Fi securities and styles, the white space of
  every contact field, and the cells of every layer of both styles (finder squares in magenta, the rest violet, runs that reach
  both edges). Equivalent mutants are marked in the source with a proof; checks that changed nothing are gone (the `empty` shortcut
  of `buildQr`, which the raw attempt repeats, the fallbacks for groups of a colour that always match, the row bound and the
  optional chaining of the run scan). (#241)
- Measured cost of the full StrykerJS run in ADR 0007 (#162): the tools in four local shards took 2.3 to over 3.5 hours each, the
  end of a run is slow where the tests use large inputs, so the shards of `web-mutants-full` get 330 minutes instead of 120. (#192)
- Mutation testing of the Python CI helpers (#161, ADR 0007 addendum): job `mutation-python` in `ci.yml` (part of
  `build`; it never skips itself) and the nightly `deep-tests.yml` run [mutmut](https://github.com/boxed/mutmut) 3
  over every `scripts/ci/*.py`, and `scripts/ci/mutation_gate.py` fails on any mutant no test noticed (`mutmut run`
  itself always exits 0). mutmut (BSD-3-Clause) is pinned with hashes in `scripts/ci/requirements-mutmut.txt` and kept
  fresh by a Dependabot `pip` entry; configuration in `pyproject.toml`. The first run found 1259 surviving mutants
  against 341 tests; about 270 new tests kill them all (exact messages, the `gh` and `docker` calls with the command
  line asserted, every boundary of the cookie gate's Rust lexer, the defaults of optional config keys), and the few
  equivalent mutants carry `# pragma: no mutate` with the proof. `coverage.py` measures line and branch coverage of
  the helpers in the same job (floor 99 %). Small changes to the helpers: their file walks skip the `mutants/`
  working copy, `check_crypto.py` reports the right line of a weak-hash dependency after a blank line, and the cookie
  gate's lexer blanks the character literal `'\''` completely. (#171)
- Shared design kit (#121, ADR 0014): the web app depends on kern (`@mozra-the-great/kern` 0.12.3, GPL-3.0-or-later), pinned as a release tarball with its sha512 in the lockfile, and selects kern's dark Code theme on `<body>`; the base components move to kern in the following pull requests. The npm license inventory reads tarball entries of the lockfile and fails on an entry it does not understand (it would have gone unchecked), and `docs/THIRD-PARTY.md` links such a package to its release. Kern issues for what the app still overrides: kern#144 (root font size), kern#145 (line height). (#169)
- Network tools (T-20, #25): **Subnet calculator** for IPv4 and IPv6 on `BigInt`, no dependency: details of a network (network, broadcast or last address, first and last usable address, netmask, wildcard mask, address and host counts with the `/31` (RFC 3021), `/32`, `/127` (RFC 6164) and `/128` cases, `/0`, the expanded IPv6 form and the IPv4-mapped form), split into N subnets or by prefix length (at most 4096 listed, a bigger split is refused instead of cut off), summary of networks, addresses and `start-end` ranges into the fewest networks plus the smallest single network that holds them all, and a contains check for an address or a network (an IPv4-mapped address is compared with IPv4 networks). **MAC address**: reads the colon, dash, dot (Cisco) and bare spellings and EUI-64, writes all of them, shows unicast, multicast or broadcast and universally or locally administered from the two bits of the first byte, the OUI prefix and the IPv6 link-local address built from it; several addresses at once. Vendor names come only from IEEE CSV files (`oui.csv`, `mam.csv`, `oui36.csv`) that the visitor downloads and chooses in the page: they are read in a worker, kept in memory and never sent anywhere, and **no IEEE data is bundled** because IEEE publishes no licence for it (SF17); the bundled snapshot and its CI refresh stay open in #25. Unit tests, an end-to-end spec per tool with the axe gate, keyboard route, live regions, 320 px reflow and German, and the privacy check on a chosen list. (#160)
- Text and generator tools (T-21, #26), five tools: **Lorem ipsum** (words, sentences or paragraphs, optional classic opening), **UUID** (v4 and v7, up to 1000 at once; every random bit from `crypto.getRandomValues`; v7 counts up inside a millisecond and over a clock that steps back, so UUIDs sort in the order they were made), **QR code** (text or URL, Wi-Fi, vCard; PNG and SVG; the *raw* and the *stuffcloud* style with the mascot in the middle at error-correction level H; every picture is decoded by `jsQR` before it is offered and the stuffcloud style falls back to raw when it does not scan; the encoded content is shown as text), **Text diff** (`diff` / jsdiff: lines or words, side by side or inline, ignore white space, folded unchanged lines; runs in a worker with a time limit, 1 MB texts in well under a second, two unrelated 1 MB texts are shown as replaced instead of freezing the page) and **Text tools** (case, sort, remove duplicates, trim, number lines, find and replace with regex in a worker with a time limit, slugs, counters). New dependencies `uqr` (MIT), `jsqr` (Apache-2.0) and `diff` (BSD-3-Clause), none with dependencies of their own; own PNG writer. Each tool has unit tests, an end-to-end spec with the axe gate, keyboard route, live regions and 320 px reflow; the downloaded QR PNG is decoded by a reader in the end-to-end test. (#159)
- Converters and formatters (T-17, #22; T-23, #28): five client-side tools, each with its a11y spec (axe in Chromium
  and Firefox, keyboard walk, 320 px reflow, German). **JSON, YAML and XML converter**: any direction, indentation,
  sorted keys, XML root name, declaration, typed XML values, swap and download; the conversion runs in a worker
  that is stopped after 10 seconds, every error names format, line and column, and the document is counted before
  it is written (every use of an alias counts again, indentation is estimated) so that a YAML alias bomb, a
  deeply nested document or a huge value count is refused. XML is read by our own reader without DTDs and without
  entities of its own (a DOCTYPE with an internal subset is refused with an explanation; nothing is ever fetched),
  compared against the browser's parser in the tests. **Base64**: text and files (a worker reads a file in pieces,
  with progress and cancel), standard and URL-safe alphabet, padding, 64/76 character lines, data URIs both ways,
  decoded text or a download, exact error positions. **JSON formatter and validator**: our own reader keeps the
  numbers as written, accepts comments and JSON5 on request (strict mode refuses them), shows the path at the
  cursor, finds a value by path, sorts keys, minifies and warns about duplicate keys. **Markdown preview**: `marked`
  (GFM, in a worker that is stopped after 8 seconds, because some texts take it minutes) and DOMPurify with a short
  allow list; the sanitised result is parsed in an inert document, pictures from
  the internet are replaced by their description (the e2e privacy check proves no request leaves), links get
  `noopener noreferrer`, headings are moved below the tool's own so the outline never skips a level, and "copy
  as HTML" copies the sanitised markup; tested against an XSS corpus of 97 payloads in jsdom and in both browsers. Decoded Base64 is never saved as
  a type a browser would run (HTML, SVG, XML, script).
  **SQL formatter**: our own tokenizer and layout (clause per line, nested queries indented, `BETWEEN` / `CASE` /
  `JOIN` aware, keyword case, 2/4/tab/one line) with a dialect choice for quotes, comments and parameters
  (standard, PostgreSQL, MySQL, SQLite, SQL Server, Oracle); only white space and keyword case change, which a
  property test checks on damaged input too. New dependencies `yaml` (ISC), `marked` (MIT) and `dompurify`
  (MPL-2.0 OR Apache-2.0); `js-yaml` and `sql-formatter` were not used because both pull `argparse`
  (Python-2.0 / PSF-2.0), which the license policy does not allow in a production tree. (#154)
- Operator-domain gate (SC-D, SF11): `scripts/ci/check_operator_domains.py` in `repo-checks` searches every
  tracked file and file name for the domains of a maintainer's list that is never in the repository: the
  Actions secret (or variable) `STUFFCLOUD_FORBIDDEN_DOMAINS` (one domain per line or comma separated; a
  secret wins). Matching is case-insensitive, includes subdomains and the Punycode form, and the reserved
  names of RFC 2606 / 6761 are always allowed; findings name file and line, never the domain. Without the
  list (pull requests from forks and Dependabot get no secrets) the step prints a notice and passes, a
  reduced check; a malformed entry fails it. Tests use reserved names only. How to set it:
  CONTRIBUTING.md, "Operator-domain check". (#153)
- Operator-domain gate: an entry of `STUFFCLOUD_FORBIDDEN_DOMAINS` that contains `@` is an exact e-mail
  address (`local@domain`, case-insensitive, whole addresses only, also with the `@` written `%40` or as an
  HTML entity), so a private address can be protected without forbidding every address at its provider; its
  domain part never becomes a forbidden domain. An invalid address fails the gate with the entry number only,
  findings read `forbidden e-mail address (entry N)` and never print the address. Tests use `*.example`
  placeholders and have a failing fixture per rule. (#156)
- ADR 0010 addendum "write-only secrets" (SF12, documentation only, implementation in #152): secret fields
  take a reference or a write-only value that is never returned and never in plain text in the database,
  audit log, export or `plan` output; stored AEAD-encrypted (XChaCha20-Poly1305) in the database under a key
  that only exists in deployment configuration (`STUFFCLOUD_SECRETS_KEY_FILE`, rotation with `secrets
  rewrap`); without a key the feature is off and references still work. SPEC 9, 10.2, 10.6, 10.7, 11, 14, 16.13
  follow; the issues #36, #39, #40, #46, #60, #119 and #120 are updated. (#153)
- ADR 0009 addendum "visibility" (SF10, documentation only): anonymous sites are always internal in every zone;
  signed-in users choose internal or public per site, only where the zone's "public sites allowed" switch
  (default off) is on. `core::hosting::may_host` already implements it; SPEC 5.2, 5.3 and the issues #45, #46,
  #54, #58, #61 and #111 are updated. (#153)
- Crypto misuse gate (#148; #151): `scripts/ci/check_crypto.py` in `repo-checks` lets salted
  password hashes, keys or salts from literal bytes and SHA-2 appear in product code only at
  the reviewed call sites (listed with reason and exact count), and fails on MD5, MD4 and SHA-1
  in code or as a dependency; it compensates the repository-wide CodeQL excludes of A-03.
- Local accounts (A-03, #33; ADR 0005 addendum "local accounts"): login with login name or
  e-mail address (`POST /api/v1/auth/login`), registration in the sign-up modes `open`,
  `invite-only` (the default; single-use admin invitations, optionally bound to an address) and
  `oidc-only` (settings group `signup`), password change (`POST /api/v1/account/password`, ends
  the other sessions), the own profile (`GET /api/v1/account`), and password reset without SMTP:
  an admin issues a single-use link valid for 60 minutes
  (`POST /api/v1/admin/users/{login}/password-reset`) or the operator runs
  `stuffcloud-app reset-link <login>`; redeeming it (`POST /api/v1/auth/password-reset`) ends
  every session. Passwords are hashed with Argon2id (OWASP defaults, `STUFFCLOUD_ARGON2_*`, the
  start-up log reports one hash's time for calibration; at most one hash per core at once) in
  NFKC form; the policy is length based (12 characters by default) with an optional offline
  breached-password list (`STUFFCLOUD_PASSWORD_BLOCKLIST_FILE`, no outside requests). An unknown
  account, a service account and a wrong password get byte-identical answers after exactly one
  Argon2id check (dummy hash), proven by the enumeration test. Failed logins are throttled in
  memory per client address (behind `STUFFCLOUD_TRUSTED_PROXIES`) and per typed login name, as a
  doubling backoff up to 15 minutes instead of a lockout, with an exemption for addresses that
  logged in before; registrations per address. Sessions per account are capped
  (`STUFFCLOUD_SESSION_MAX_PER_USER`, default 10, the oldest ends) and expired sessions and tokens
  are purged every 10 minutes. `STUFFCLOUD_BOOTSTRAP_ADMIN_*` now creates the first admin. New
  problem types `invalid-credentials`, `signup-closed`, `limit-reached`, `too-many-requests`,
  field error code `taken`, fuzz targets `account` and `forwarded_for`, migration
  `0003_accounts`; the `argon2` crate (MIT OR Apache-2.0) is the only new dependency. CodeQL: two query excludes with their reasons in `.github/codeql/codeql-config.yml` (`rust/hard-coded-cryptographic-value`: all hits are fixed test passwords; `rust/weak-sensitive-data-hashing`: SHA-256 is only the lookup key into the public offline breached-password list). `Writable` gets an associated `RULES` list (default: none) and a default `validate`, so a resource without rules (`signup`) needs no empty override. (#142)
- Developer extras (T-22, #27): six client-side tools, no new dependency. **Hash and checksum**
  hashes a text with WebCrypto (SHA-1, SHA-256, SHA-384, SHA-512) and a file of any size piece by
  piece in a worker, with progress and cancel: WebCrypto cannot hash a stream, so a file goes
  through incremental hashers of our own (constants derived from the FIPS 180-4 definition, every
  digest tested against `node:crypto` and WebCrypto, also past 512 MiB); about 10 MiB/s for all
  four at once. It compares the result with a pasted checksum and labels SHA-1 as a checksum for
  accidents, not for tampering. **Password generator** uses `crypto.getRandomValues` only, with
  rejection sampling (no modulo bias) and every chosen kind of character guaranteed; the entropy shown
  is exact (inclusion and exclusion over the kinds). **Regex tester** runs the match in a worker that
  is stopped after 2 seconds, so catastrophic backtracking cannot freeze the page, lists matches,
  groups and named groups, marks them in the text and explains the pattern part by part in German
  and English. **URL** encodes and decodes (component, whole URL, form data) with the position of a
  broken percent sequence, and parses a URL into its parts and query parameters; nothing is opened.
  **JWT decoder** shows header, payload and time claims, warns that nothing is verified and checks
  the signature (HS, RS, PS and ES 256 to 512) with a pasted key in WebCrypto: the key kind must fit
  the algorithm (a public key is never taken as an HMAC secret), `none` is never "valid", private
  keys are refused; tokens and keys are never logged, stored or sent (a test scans the sources,
  the Playwright privacy check watches them). **Timestamp converter** reads epoch seconds or
  milliseconds and ISO 8601, shows seconds, milliseconds, ISO in UTC and in a zone, the date in words,
  the HTTP date and the distance to now, resolving clock times in a zone (skipped hour is an error,
  repeated hour takes the earlier moment). Fixed on the way: the shared time zone helper read years
  below 100 as 19xx. New `TextArea` in `src/app` (kern candidate, #121). Tests: unit, property and
  component tests per tool (JWT keys and signatures are generated at run time, signatures come from
  `node:crypto`) and a Playwright spec per tool (axe gate in both browsers, keyboard routes, live
  regions, German, 320 px; a runaway pattern is stopped and the page works again afterwards). (#149)
- PDF merge, split and page tools (T-10, #15): three client-side tools (`pdf-merge`, `pdf-split`,
  `pdf-pages`) on pdf-lib 1.17.1 (MIT) for editing and pdf.js 6.5.438 (Apache-2.0) for page
  pictures, both in workers (two pools of two). Merge orders any number of files with
  buttons and keyboard; split cuts by page ranges (`1-3, 5, 8-`), every N pages or a selection
  and offers the results as single files or one ZIP (own stored-only ZIP writer); the page editor
  rotates, deletes and reorders pages in a keyboard-operable grid with undo and redo. The result is
  a new document (`copyPages`): bookmarks, form fields and metadata are not carried over, and the
  tool descriptions say so. Limits: 400 MiB, 10 000 pages, 1000 files (200 for merge); encrypted,
  broken, empty, too large and out-of-memory files each get their own message. Shared code lives in
  `src/pdf/` (ADR 0013). Measured in Chromium with 100 MB / 500 pages: merge 0.87 s, worst frame
  28 ms, no long task; page pictures for all 500 pages after 2.4 s, save 1.1 s. Licence policy:
  `0BSD` (tslib, a runtime dependency of pdf-lib) joins the allow list of `deny.toml` and
  `scripts/ci/license-policy.toml` and leaves `[dev_only]`; the unused `@napi-rs/canvas` binding
  of pdf.js is overridden out of the dependency graph. Tests: table-driven and property tests
  (all 31 page subsets of a five-page file), component tests and a Playwright spec per tool (axe
  gate in both browsers, keyboard routes, live regions, German, 320 px). (#144)
- CRON expression and user-agent parser (T-19, #24): two client-side tools, no new dependency
  (own code instead of cron-parser, cronstrue and ua-parser-js; v2 of that library is AGPL). The CRON
  tool reads the 5-field, 6-field (seconds first) and 7-field (year last) forms, the macros
  (`@daily` and friends) and the Quartz extras (`?`, `L`, `L-n`, `LW`, `nW`, `nL`, `n#k`), reports every
  wrong field with its range, explains the schedule in plain German and English, and lists the next
  1 to 50 runs in any time zone the browser knows (through `Intl`, no tz database): a time the clock
  skips is not run, a time that happens twice runs once unless the schedule runs in every hour, and
  the day-of-month and day-of-week fields combine as in Vixie cron (either, or both when one starts
  with `*`). The user-agent tool names browser, engine, operating system, device (type, maker,
  model) and CPU architecture, tells crawlers and HTTP tools apart, notes what browsers hide
  (Windows 10 and 11, macOS 10.15.7, reduced Android strings), reads the visitor's own string only
  when a button is pressed and copies the result as JSON. Tests: a corpus of 69 real user-agent
  strings and 108 CRON expressions with German and English text, seeded random inputs for both
  parsers, DST and half-hour zones, component tests and a Playwright spec per tool (axe gate in both
  browsers, keyboard routes, live regions, German, 320 px). (#143)
- Colour picker and unit converter (T-18, #23): two client-side tools, no new dependency. The
  colour picker reads and writes HEX, RGB, HSL, OKLCH and CMYK (an OKLCH colour outside sRGB loses
  chroma until it fits, and says so), copies each format, checks the WCAG 2.2 contrast of two
  colours (ratio cut, not rounded up, with the five AA/AAA requirements as text) and takes a palette
  from an image by median cut (decoded in the browser; the file never leaves it). The unit
  converter covers length, mass, temperature, data, time, speed, area and volume, searchable in
  English and German, with a significant-digits control, a table of every unit of the category,
  decimal (kB) and binary (KiB) data units kept apart, temperature offsets and absolute zero
  refused. Results are announced in live regions, copying is confirmed in the toast region, and both
  tools have table-driven tests, a Playwright spec with the axe gate and a keyboard route, and a
  German state. App-local `CopyButton` and `ToolStatus` are candidates for kern (kern#72). (#140)
- Roles and central authorisation (A-07, #37; ADR 0005 addendum "authorisation"): one pure
  decision function in `core` (`policy::decide`, deny by default) over the permission matrix of
  SPEC 6 (`<area>:<read|write>`, which is also the token scope), with the zone-level hosting
  rules of ADR 0009 (`hosting::may_host`: enabled flag, roles or an allow-list of accounts,
  anonymous hosting, public sites; anonymous sites are internal, temporary and script-free). A
  token has its scopes intersected with the role its owner has now, so it never exceeds its
  owner and admin scopes stop working when the owner loses the admin role; service accounts have
  tokens only and are refused as a session and at login. Routes are registered only together
  with their requirement (`public`, `session` or a permission), the guard in front of each one
  answers 401 or 403, and the application refuses to start when an OpenAPI operation has no
  declared policy. Refusals of authenticated accounts are audited with internal ids only (at
  most one row per minute per account and rule) and all refusals are counted. New
  `docs/api/permissions.md` (generated by `stuffcloud-app permissions`, a test keeps it
  current), matrix and property tests, a regression corpus of scope texts and the fuzz target
  `scope`. (#139)
- Auth data model, sessions and CSRF protection (A-02, #32; ADR 0005 addendum): migration
  `0002_auth` adds `users`, `credentials`, `oidc_identities`, `recovery_codes`, `sessions` and a
  `category` for security events in `audit_log`. Sessions use random tokens stored only as
  SHA-256 hashes, `__Host-` cookies (`Secure`, `HttpOnly`, `Path=/`, never `Domain`), idle and
  absolute timeouts (`STUFFCLOUD_SESSION_IDLE_MINUTES`, `STUFFCLOUD_SESSION_ABSOLUTE_HOURS`),
  rotation, a new session on every login (fixation), logout and logout everywhere
  (`GET`/`DELETE /api/v1/auth/session`, `DELETE /api/v1/auth/sessions`); a role change ends the
  account's sessions. Every state-changing request without an `Authorization` header needs an
  `Origin` equal to the app address, `Sec-Fetch-Site: same-origin` when sent and an
  `X-CSRF-Token` matching the CSRF cookie and the session (`403 csrf-rejected`); the app reads
  only its own cookie names, so cookies tossed by same-site hosted sites are ignored. Writes need
  an admin session until A-07 (`403 forbidden` otherwise); resource writes and security events
  are audited with internal ids only. The typed client sends the CSRF header (`csrfToken`
  option). CI: the static cookie gate `scripts/ci/check_cookies.py` in `repo-checks`, an
  integration test of every route's `Set-Cookie` and CSRF refusals, property tests, an attack
  corpus and the fuzz targets `cookie_header`, `origin` and `csrf_check`. (#133)
- API skeleton (A-01, #31): `crates/app` (axum) serves the LAN API under `/api/v1` with the
  resource conventions of ADR 0010 built once for every resource: idempotent `PUT`
  (`created` / `updated` / `unchanged`, an unchanged write touches nothing and writes no audit
  row), `GET` with the writable shape plus `meta`, strong `ETag` with `If-Match` /
  `If-None-Match` (`412`), `?dry_run=true` with a field diff, strict bodies (unknown fields
  other than `meta` refused) and RFC 9457 problem details listing every invalid field with a
  JSON Pointer (`docs/api/problems.md`). First resource: the settings group `reserved-names`;
  writes answer `401` until accounts exist. `crates/db`: SQLite via `rusqlite` in WAL mode with
  a checksummed migration runner, the resource store and the audit log (ADR 0001 addendum).
  Configuration from the environment, validated at startup with every problem listed, secrets
  also as `_FILE`; one-time bootstrap from a configuration file (SPEC 10.7). `/healthz`,
  `/readyz`, Prometheus `/metrics`, JSON logs without client addresses, tokens or query
  strings (redaction tests), security headers, body size and time limits, graceful shutdown on
  SIGTERM. The OpenAPI document is generated from the handlers (`docs/api/openapi.json`, also
  served at `/api/v1/openapi.json`) and the typed client of `web/packages/api-client` from it;
  the new CI job `openapi` fails when either is stale. New fuzz targets `entity_tags`,
  `write_query` and `writable_body`; `mutants` runs in six shards. Docker image `app`
  (multi-stage, pinned toolchain, distroless, non-root) joins the dev stack: Caddy proxies
  `/api/*` to it instead of the `501` placeholder, the smoke test drives the API. The OpenAPI
  breaking-change check will use `oasdiff` (ADR 0010 addendum) (#132).
- `web/`: accessibility baseline and automated checks (T-05, #13), `docs/ACCESSIBILITY.md`. The `a11y`
  gate of the e2e job now runs axe (`@axe-core/playwright`) after every state the specs put on screen,
  in Chromium and Firefox: any violation of the WCAG 2.0 to 2.2 A/AA or best-practice rules fails the
  build, whatever its impact, with the rule, element and help link in the report. New specs: `a11y`
  (the gate can fail; German, phone, every category tab, search dialog, error page, gallery with dialog
  and toasts, worker lab states, missing capability; reflow at 320 px), `keyboard` (every page walked
  with Tab in document order without a trap, visible and uncovered focus, search dialog, phone menu,
  tabs arrow keys, dialog focus return, drop zone and a tool used with the keyboard only, live
  regions) and `motion` (`prefers-reduced-motion`: no running animation, no timed transition, no smooth
  scroll on every page; the same pages move with the setting off; switching while open). axe also runs on
  every component and on the shell in the unit tests (`tests/a11y-components.test.ts`). The keyboard
  map, focus and live-region rules are documented; `pnpm new-tool` now also creates
  `e2e/specs/<id>.spec.ts` (axe + keyboard-only walk), and from now on every tool and page needs it.
  New dev dependencies `@axe-core/playwright` and `axe-core` (both MPL-2.0, already in the license
  allow list; dev tooling only, never shipped). (#131)
- `web/`: Playwright end-to-end tests in Chromium and Firefox (T-06, #14). New CI job `e2e` (in `needs` of
  `build`, no retries, report and smoke screenshots uploaded) runs against the built app: the app shell
  (focus on the `h1` and the live-region announcement after a navigation, 404, language switch without a
  reload, Ctrl/Cmd+K search, phone menu), the sample tool of the registry in navigation, search and
  routing, and the worker pool with real workers (queueing, progress, cancelling terminates the worker,
  upload, drop and download). Privacy test (SPEC 14): every e2e test fails when the page sends anything
  but a `GET` of an own asset or a piece of an uploaded file appears in any request (raw, hex, base64,
  base64url, percent-escaped; workers included); a test-only tool that leaks four ways proves the check
  can fail. `e2e/support/a11y.ts` is the seam for the axe gate of T-05 (off). New dev dependency
  `@playwright/test` (Apache-2.0). `docs/SPEC.md` 14. (#130)
- Dev environment (F-04, #7): `compose.dev.yml` starts Caddy and Mailpit with one command. Caddy
  serves the real web build on the app address with the index fallback for deep links (a missing
  asset stays a 404), a placeholder site on every name below the site base, the Mailpit UI, and a
  `501` problem document on `/api/*` until `app` exists; two listeners as in ADR 0009 (the tunnel
  listener is not published, every name that is not a public site gets the same `404`). Names are
  `*.localhost` only; `.env.example` documents every variable (checked against the compose file,
  no secrets, reserved names only), `secrets/` is git-ignored. Every service is non-root, read-only,
  `cap_drop: ALL`, `no-new-privileges`, health-checked, pinned by digest and bound to loopback; CI job
  `dev-stack` enforces this with `scripts/ci/check_container_hardening.py` for every compose file
  and Dockerfile it finds (and on the running containers), validates the Caddyfile and runs
  `scripts/ci/dev_stack_smoke.py` (deep link, cookie isolation between app and site origin, tunnel
  listener, SMTP into Mailpit). Dependabot gets the `docker` and `docker-compose` ecosystems. The
  Rust Dockerfiles follow with `app` (A-01) and `edge` (H-19), as decided in SF1.
- `web/`: tool registry, manifest schema, worker pool and `pnpm new-tool` (T-04, #12). A tool is a
  directory `src/tools/<id>/` with a `manifest.ts` (id, category, message keys for name, description
  and keywords, design sticker, `runsIn`, required capabilities, size budget, lazy `load()`); the
  registry builds navigation, search (id, name, keywords in both languages) and one lazy route per
  tool from the manifests alone, and `ToolFrame` gives every tool page its one `<h1>`, the sticker, the
  description, the "files stay in this browser" note and a notice when the browser lacks WebAssembly,
  Web Crypto or Workers. The schema reports every violated rule, rejects unknown fields, requires
  `fileContent: "stays-in-browser"` and refuses `runsIn: "server"`; a Vite plugin runs it over
  `src/tools` so a bad manifest fails `vite build`, and a source scan fails on any network API in a
  tool. `tools.config.json` disables tools until the admin toggle (A-09). `@stuffcloud/tools` gets a
  worker pool with progress, cancellation (aborting stops the worker), a FIFO queue and crash
  recovery, plus `serveWorker` for the worker side. `pnpm new-tool <id> [--worker]` scaffolds the tool,
  its test and both catalogue texts. No new external dependency. `docs/adr/0012-tool-registry-and-worker-pool.md`,
  addendum to ADR 0004, SPEC 7. (#128)
- `web/`: app shell, router and i18n (T-03, #11). Header with tool navigation, search dialog
  (Ctrl+K / Cmd+K) and language switch, footer, skip link, offline notice; a small History-API
  router with lazy-loaded pages and one lazy route per tool (`/tools/<id>`, deep links), not-found
  page with the ghost mascot, error state with retry (load and render failures); on every
  navigation focus moves to the page heading, the title is announced in a live region and
  `document.title` follows. German and English catalogues with typed keys, placeholders, CLDR
  plurals, `Intl` number/date formatting, browser-language default and a manual switch that
  applies without a reload; the `web` job fails on a missing, unused or inconsistent key and on
  literal text in the shell. No new dependency. `docs/adr/0011-spa-routing-and-i18n.md`, addendum
  to ADR 0001, SPEC 13. (#127)
- `docs/adr/0010-api-first-and-configuration-as-code.md`: API-first and configuration as code
  (#116, SF9). No UI-only features; resources with natural keys, idempotent `PUT`,
  `ETag`/`If-Match`, dry-run and RFC 9457 errors; secrets only as references to deployment
  configuration; scoped tokens with admin scopes and service accounts; full CLI parity with
  `validate`/`plan`/`apply -f`; bootstrap from environment and files; the zones and settings of
  ADR 0009 as declarative resources; own Ansible collection and OpenTofu provider later, their
  repository location decided when each is built. (#126)
- `CLAUDE.md`: rule "API-first (no UI-only features)": a PR that adds a UI action adds the API
  endpoint, the CLI command and their tests. (#126)
- `docs/adr/0009-zone-model-and-shared-domain-isolation.md`: the zone model of SF5. Any number of
  admin-managed zones, each usable on the LAN and from the internet; visibility per site
  (`internal`/`public`); per-zone policy (who may host, trusted-accounts allow-list, anonymous
  hosting, public sites, extra reserved names, optional sub-level, interstitial); the app on its
  own address that may share a registrable domain with sites, isolated by `__Host-` cookies
  without `Domain=`, an `Origin` check and CSRF tokens; the internet origin decided by a separate
  tunnel listener, never by a header; a PSL entry optional. (#125)
- `web/`: `Mascot` component and mascot catalogue for the nine animals of `docs/design` (SVG used
  from the design folder, one copy): integer scales only with `image-rendering: pixelated`, a
  reserved box (no layout shift), the design's two-pose bob as a `transform` keyframe animation
  with `steps(1)` (no script per frame), paused off-screen and in hidden tabs, the still pose
  under `prefers-reduced-motion`, decorative by default (`aria-hidden`), no text. Shown in the
  component gallery. (#113)
- `docs/adr/0008-pixel-art-animation-runtime.md`: the animation runtime decision of T-02 with
  measurements (CSS transform keyframes chosen over canvas loops and `background-position`
  sprite sheets: 1.5 % vs 18 to 22 % main-thread load for one mascot at a 6x CPU slowdown, no
  layout shift, no dropped frame), recorded in the ADR index and SPEC 12 and 16. (#113)
- `web/apps/web/bench/`: dependency-free animation benchmark (`node bench/run.ts bench`,
  `verify`, `size`) that drives a headless Chrome over the DevTools protocol and compares CSS,
  sprite-sheet and canvas variants (frame budget, main-thread time, layout and style
  recalculation counts, layout shift, code size); never part of the build, its logic is unit
  tested and counted in the coverage floor. (#113)
- `web/`: design tokens as CSS custom properties, generated from the `:root` rule of
  `docs/design/prototypes/stuff.css` (`pnpm tokens`; a unit test and `pnpm tokens:check` fail while
  `src/styles/tokens.css` is stale), plus `theme.css` for the colours the mockups use without a
  name, the spacing scale and the control sizes (a test checks that every literal exists in
  `docs/design`). Dark only, visible focus, `prefers-reduced-motion` and forced-colors handled. (#112)
- `web/`: self-hosted Silkscreen, Inter and JetBrains Mono (OFL-1.1, Latin and Latin Extended
  woff2, recorded with SHA-256 in `docs/THIRD-PARTY-ASSETS.md`); the build never inlines assets
  and a test builds the app and fails on any external or `data:` reference in CSS and HTML. (#112)
- `web/`: base Svelte components `Button`, `LinkButton`, `Input`, `Select`, `Checkbox`, `Tabs`,
  `TabLinks`, `Card`, `Tile`/`TileGrid`, `Dialog` (native modal `<dialog>`), toasts (`Toaster`,
  `ToastRegion`), `Progress`, `CodeBlock` and `FileDropzone`, following the mockups, with
  touch targets of at least 44 px (48 px icons), and a component gallery page (`gallery.html`).
  Automatic WCAG 2.2 AA contrast checks over the token pairs and 247 unit and component tests
  (coverage 99 % lines, 97 % branches). New dev dependencies: `@testing-library/svelte`,
  `@testing-library/dom`, `@testing-library/user-event` (MIT). (#112)
- `docs/adr/`: architecture decision records 0001 to 0007 (stack incl. the plain Vite SPA variant,
  static-only hosting and origin isolation, storage abstraction, client-side-first tools, auth
  model, the `edge` process and the shared `core` crate, test strategy), each with status,
  context, decision, consequences, open points and alternatives considered, plus an index with
  the template and the numbering rule. Linked from README, CONTRIBUTING, CLAUDE.md and SPEC.
  The SQLite driver (`sqlx` or `rusqlite`) stays open in ADR 0001 until A-01. (#110)
- CI: job `licenses` (part of the `build` gate) fails when any npm package of `web/`, production
  or dev and including the native packages of other platforms, has a license outside
  `scripts/ci/license-policy.toml` (same allow list as `deny.toml`, kept identical by a unit
  test; unknown or missing licenses fail; dev/build-only licenses and odd license fields need a
  documented entry). The inventory installs the locked packages with `--ignore-scripts` into a
  scratch directory and fails if a locked package would go unchecked. (#109)
- `docs/THIRD-PARTY.md`: generated list of every runtime dependency (Rust and npm) with version,
  license and source, from `Cargo.lock` and `web/pnpm-lock.yaml`; the `licenses` job fails when it
  is stale (`python3 scripts/ci/third_party.py --write`). `docs/THIRD-PARTY-ASSETS.md` records
  WASM modules, model weights, fonts and data files that are in neither package tree. (#109)
- Tests for the license tooling (SPDX parser, policy, inventory, report). (#109)
- CONTRIBUTING.md and CLAUDE.md: how to add a dependency and which license rules apply. (#109)
- CI: job `web` in `ci.yml` runs `pnpm lint`, `typecheck`, `test` (95 % coverage floor
  per package) and `build` for `web/` as four parallel checks (frozen lockfile, pnpm
  from corepack, cached pnpm store, Node from `.nvmrc`) and is part of the `build`
  gate, so `build` fails on any frontend lint, type or test error. CodeQL analyzes
  `javascript-typescript` (`security-extended`, fails on any result) and Dependabot
  opens grouped weekly npm PRs for `/web` (7-day cooldown). (#107)
- `web/` frontend workspace (pnpm 12, Node 24): `apps/web` (Svelte 5 + Vite single-page
  app), `packages/tools` (validated tool ids and manifest) and `packages/api-client`
  (`openapi-fetch` wrapper and the schema generation script; the generated client
  follows with `app`). TypeScript strict (`noUncheckedIndexedAccess`,
  `exactOptionalPropertyTypes`), type-aware ESLint with `no-explicit-any` as an error
  (proved by a test), Prettier, Vitest with a 95 % coverage floor in every package,
  committed lockfile; all dependencies are GPL-3.0-compatible. (#106)
- Rust workspace with `crates/core`: `SafeRelPath` (upload path hardening: NFC,
  no traversal, no hidden, control, invisible or Windows-reserved names, length
  and depth limits) and `Subdomain` (label rules, reserved names, no Punycode,
  unbiased generation from caller-supplied random bytes), with unit, property
  (proptest) and regression tests; strict workspace lint set (`unsafe` forbidden,
  no `unwrap`/indexing/unchecked arithmetic), pinned toolchain, release profile
  with overflow checks. (#101)
- `fuzz/`: cargo-fuzz targets `safe_rel_path` and `subdomain` with invariant
  checks, seeds and a dictionary. (#101)
- `deny.toml`: cargo-deny gate for RustSec advisories, GPL-3.0-compatible
  licenses, crates.io-only sources and wildcard versions. (#101)
- `deep-tests.yml`: nightly long fuzzing with a cached, minimised corpus, full
  mutation run, Miri, 500 000 property-test cases, fresh advisories and the beta
  toolchain. (#101)
- Label `area/api` (the backend label the issue backlog already uses) with path
  rules for the Rust files. (#101, #105)
- `codeql.yml` (CodeQL advanced setup, `security-extended`, Rust, Python and
  Actions): runs as job `codeql` inside `ci.yml`, so the required `build` check
  covers it, fails on any result, and runs weekly on `main`; config in
  `.github/codeql/codeql-config.yml`. (#103)
- `docs/SPEC.md`: project specification (draft 0.2) with the decisions of the
  requirements interviews. (#3, #76, #78)
- `docs/design/`: design reference with the final style (dark grid, pink and
  violet), tokens, page library for desktop and mobile in `prototypes/` (72 mockups,
  `stuff.css`), mascots and easter eggs, 17 seasonal and special-day decoration
  sets with the theme button, and `THEME-TEXTS.md`. (#75, #76, #80, #83, #84, #89)
- Sprite generators `docs/design/tools/mascots.py`, `seasons.py` and `stickers.py`
  (ASCII art to SVG) and 42 pixel tool stickers, one per tool. (#85, #87)
- Tool pages show their sticker beside the title (`.tt` in `stuff.css`). (#88)
- `docs/design/stuffcloud-design-system.pdf` and its build system
  (`docs/design/tools/pdf/`: `build.py`, `shots.py`, `build_book.py`); a design
  change must rebuild the PDF in the same PR, enforced by the `build` check
  (`source_hash.py`, `pdf-source.sha256`) and supported by the "Rebuild design PDF"
  workflow (`design-pdf.yml`); documented in `CLAUDE.md`, `CONTRIBUTING.md`, the PR
  template and `docs/design/README.md`. (#91, #92)
- Changelog rule: every PR with a visible change adds an entry under
  `[Unreleased]`; documented in `CLAUDE.md`, `CONTRIBUTING.md` and the PR template. (#90)
- CI building blocks from nagellacke and homelab-infra, stack-agnostic: `ci.yml`
  skeleton (job `build`), `workflow-lint.yml` (actionlint + zizmor),
  `secret-scan.yml` (gitleaks) with `.gitleaks.toml`, `dependabot.yml`, opt-in
  labels-as-code (`labels.json`, `labels.yml`, `scripts/ci/`) and a ruleset
  template under `.github/rulesets/` (not auto-applied).
- `docs/TEMPLATE-SETUP.md`: secrets, runner choice, rulesets and costs of a new repo.

### Changed
- `deny.toml` bans `aws-lc-sys`, `aws-lc-rs` and `openssl-sys`, so TLS stays on rustls with `ring` until #277 decides a post-quantum provider; the ADR 0015 addendum (2026-12-09) also names the personal data a recording of the SMTP hop keeps and recommends rotating the relay password and restricting the sending account (security review of #278). (#280)
- Web UI, first page load (#264, [ADR 0011](docs/adr/0011-spa-routing-and-i18n.md) addendum): the texts a tool shows inside its own page (German and English) are a message scope in `src/i18n/tools/<id>.ts` (`defineMessages`, typed keys, the catalogue check runs on every scope) and load with the tool's lazy chunk; what the PDF tools share is `src/i18n/shared/pdf.ts`. The shell catalogue keeps the chrome, the shared strings and `tool.<id>.name|description|keywords`, so the shell script drops from 105.04 to 62.93 KiB gzip (`scriptKb` 115 to 73), the Lighthouse performance score no longer falls with every new tool, and the language switch inside an open tool needs no reload. Twenty tool budgets rise by 1 to 4 KiB for their own texts (numbers in `docs/PERFORMANCE.md`). `pnpm new-tool` creates the tool's catalogue. The `lighthouse` job now uploads its reports (the directory is hidden and was skipped).
- CI: the `e2e` job runs as two parallel legs, `e2e (chromium)` and `e2e (firefox)` (matrix on the same job id, one Playwright project, browser cache and report artifact `playwright-report-<browser>` per leg), so a leg stays inside its 20-minute timeout as tools are added; `build` still fails when any leg fails, is skipped or cancelled. No retries, no test and no browser dropped. (#259, #260)
- `.gitignore` also excludes the local `Prompts, Claude & Files/` folder (queue prompts and work files, never committed) (#258).
- CLAUDE.md (CI section): the full StrykerJS run (`web-mutants-full`) is described as nightly, on demand too, since the nightly schedule of #251 (#162, #257).
- End-to-end privacy check, page addresses ([ADR 0017](docs/adr/0017-offline-service-worker.md) addendum): the page's own document requests are no longer exempt from the `query` rule. A navigation or a frame to `/?d=<data>` is reported (data that is compressed or encrypted passes the `content` rule); the one query string of the app, `/tools?category=<id>` with `<id>` one of the closed list of tool categories (a reload or deep link of the filtered list), stays allowed, and so does the worker's pass-through of that navigation. Any other query on a page, a second parameter or an unknown category value fails `query`. The path of a page stays free (any route, the not-found page included). `leaky-tool` gets a fifth leak, a disguised copy of a file in the address of a frame; it fails the check in Chromium and Firefox with only the `query` rule firing. Unit tests cover both sides, in the browser record and in the server log. Closes the open point of #249. (#252)
- End-to-end privacy check, offline service worker (SF26, [ADR 0017](docs/adr/0017-offline-service-worker.md) addendum): the three exemptions of the worker are confirmed and tightened. The shell fetch of `/` and the navigation pass-through now apply to the resource type `fetch` only, and a navigation covers exactly one pass-through (a count per URL instead of a set, so a repeat fails). Firefox is covered: the end-to-end static server (`scripts/static-server.ts`, `onRequest`) logs every request it receives, `serveBuildCopy` hands the log to the `serverLog` fixture option, and the offline spec checks it against the same rules (method, body, path, query, content, `Host` as origin) in both browsers, so the leak test with a test-only worker now runs in Firefox too. Unit tests cover both sides of the new rules. Document requests of the page with a query stay exempt (own issue, #249). `CLAUDE.md` names the page's read of the season setting among the exemptions (approved as SF30 a). (#250)
- kern 0.17.0 (kern#228, ADR 0016 addendum): the header's `ThemeToggle` is used with `themeControl={false}` and `size="sm"`. It shows only the
  season button and never touches the page theme, and the button is as high as the search and language buttons and starts at the
  edge in the phone menu. That replaces the one-entry `themes` workaround and the local header CSS rule for the height and the
  start margin (both removed; the header looks byte-identical in screenshots at 1280 and 390 px). The season button's accessible
  name is now "{name} (season)" ("{name} (Saison)"), the visible text stays the set name; the unit and end-to-end tests use the new
  name, and `ThemeToggle` adds one wrapper element (`div.k-theme-group`). No budget changes (`docs/PERFORMANCE.md`). Integrity
  `sha512-ZLbx0lMy…xtyQ==` and sha256 `9b419f76…a700` checked against the release notes and the attached `.sha256`/`.sha512`. (#238)
- kern 0.17.1 (kern#193): `--k-ok` in the Pop light and Line light variants is a little darker so `StatusMessage tone="ok"` text passes 4.5:1 on `--k-bg-sunken`. stuffcloud uses the Code theme, which is unchanged: the package differs from 0.17.0 only in `dist/themes/brands/pop.css` and `line.css` (neither is bundled), and 32 before/after screenshots (8 pages, 1280 and 390 px, light and dark scheme) are pixel-identical. No budget change. Integrity `sha512-9y6n6QN5…vpIA==` and sha256 `3d5c9d29…4eb3` checked against the release notes and the attached `.sha256`/`.sha512`. (#254)
- kern 0.16.3 and kern's `Sticker` on the stage (SF27, SF28, kern#208, ADR 0014): `Sticker.svelte` draws kern's `Sticker` with `stage` instead of `Mascot` with code art, so the stickers in the tool tiles and in the header of every tool page stand on kern's stage panel with its 2 px outline. The sticker is 28 px wider and higher (12 px padding and the outline on each side), so a tile and the page header are about 28 px higher. kern's `Sticker` costs about 1.2 to 1.3 KiB gzip per tool page, so the script budgets of eleven tools go up by 1 KiB each (`base64`, `cron`, `diff`, `hash`, `json-formatter`, `lorem`, `password`, `pdf-pages`, `sql-formatter`, `textops`, `uuid`; `docs/PERFORMANCE.md` has the measured numbers). Integrity `sha512-dykOA4Sp…TCjQ==` and sha256 `0fe5bd34…02033` checked against the release notes and the attached `.sha256`/`.sha512`. (#229)
- vite 8.4.1 (was 8.3.8; Dependabot proposed 8.4.0 in #226): since 8.4 the build manifest lists Web Worker scripts (`_worker_assets/...`, `isWorker`), so the performance budget check counted them as chunks and charged the PDF tools no worker assets at all (`pdf-split` assets 0 instead of 695 KiB). `scripts/perf-budget.ts` skips `isWorker` entries when it separates chunks from assets, with a test. (#228)
- Shell script budget 107 to 112 KiB gzip (`perf-budgets.json`, [docs/PERFORMANCE.md](docs/PERFORMANCE.md)): svelte 5.59.2 (npm minor/patch group, #222, continued in #225) grows the shell by about 4.5 KiB; `THIRD-PARTY.md` follows the lockfile. (#225)
- Dependabot groups every `github/codeql-action` step into one PR: `init` and `analyze` must run the same version, and a PR that bumped only one of them failed the `analyze` job ("Loaded a configuration file for version 4.39.5, but running version 4.39.3"). The `init` and `analyze` bump to 4.39.5 (#223, #224) go in together. (#223)
- Playwright service worker network reporting: the config, the fixture comment, the e2e README and ADR 0017 no longer claim it is "on by default since 1.5x" (not checked). They state what was read in the installed Playwright 1.65.1: Chromium reports a service worker's requests unless `PLAYWRIGHT_DISABLE_SERVICE_WORKER_NETWORK` is set, and the experimental switch is not read there; older releases are marked unverified. Firefox is stated as observed: an experiment with Playwright 1.65.1 showed the server receiving the worker's requests while `context.on('request')` did not, so the docs say "did not report" for that version only. Comments and docs only, the fixture and its exemptions are unchanged. (#216)
- kern 0.16.1 follow-ups (kern#208, kern#209, ADR 0014): the local `.k-table { position: relative }` rule is gone from `theme.css` (fixed in kern; the 320 px reflow checks stay green). kern's `Sticker` was measured again and not adopted: it still adds 1.3 to 1.4 KiB gzip to every tool page (11 tool budgets exceeded in the build of `tests/build-output.test.ts`), so `Sticker.svelte` keeps `Mascot`; numbers are on kern#208. (#217)
- kern 0.16.1 (kern#208, kern#209, ADR 0014): patch bump over 0.16.0, no breaking change. Integrity `sha512-BGH2NGQR…Fgd+Pg==` and sha256 `6a2dabae…13500` checked against the release notes and the attached `.sha256`/`.sha512`; the license gate and `THIRD-PARTY.md` follow the lockfile. `Sticker` imports only its art module, not the whole sticker catalogue (kern#208), and a visually hidden column header no longer widens a table that scrolls sideways (kern#209). No code change and no size budget change in this PR. (#215)
- ADR 0014: final addendum for #202 (the cron combobox, the tables, the colour picker and the header are kern's; only the two diff tables stay plain markup) and the "Tools" rule of CLAUDE.md says so. (#213)
- Colour tool: the picker next to each colour field is kern's `ColorPicker` without its own text field (`field={false}`, kern 0.16.0, kern#201) instead of `<input type="color">`: the same panel in every browser (saturation and brightness area, hue slider), texts from the catalogues in German and English (three new keys `color.picker.area`, `.areaText`, `.hue`), a button named by the tool's label plus the current colour, and a commit when the visitor settles on a colour. The `color` budget goes from 27 to 34 KiB (`docs/PERFORMANCE.md`). (#211)
- Header from kern's `Navbar` (#202, ADR 0014): brand, the Tools link and, on a phone, search and language inside the menu panel (`actionsInMenu`, kern 0.16.0, kern#202). At 320 px the header is one row of about 80 px instead of the hand-made menu's rows, a click on a link or on search closes the panel, Escape returns the focus to the menu button, and a menu opened by keyboard puts the focus on its first link. The button has one name (`nav.menu`, with `aria-expanded`) instead of Open/Close, the two old keys are gone; the brand name is a size smaller below 400 px so it leaves room for the button. The header loses its cell borders for kern's raised bar. (#210)
- Result tables from kern's `Table` (#202, ADR 0014): the tables of the colour contrast, cron runs, JWT times, MAC detail and list, regex matches, the three subnet tables, timestamp, units, URL parts and parameters and the user agent result are kern's `Table` (thirteen tables in ten tools; the two diff tables stay plain markup, they are code lines, not data). Row headers are real `th scope=row` cells (kern#198), the copy-button columns have a visually hidden header (kern#199), and a MAC line that cannot be read is one cell over the rest of the row (kern#200, `colspan`). Tables with copy buttons stack into cards on a phone (they stay reachable at 320 px); the others stay tables and scroll inside their box. A tool's own box no longer widens the page when a table is wider than the screen. The script budgets of nine tools go up by 5 to 7 KiB (`docs/PERFORMANCE.md`: `Table` adds 2.4 to 2.9 KiB gzip to each). (#209)
- Pixel art from kern (#199 part 2a, ADR 0014): the mascots, the 42 tool stickers, the logo and the QR code's mascot are read from `@mozra-the-great/kern/assets/code` (kern 0.16.0; files byte-identical to `docs/design/prototypes`, which stays as the frozen reference) instead of from `docs/design`; the web build and the dev-stack Docker build no longer need that folder. The stage panel behind the mascot is kern's `--k-bg-stage` (kern#188), the last app-local token `--sc-stage` is gone. The sticker keeps kern's `Mascot` with code art: kern's own `Sticker` brings its catalogue module along, which every tool page would download through `ToolFrame` (about 2.7 KiB gzip each, 19 budgets over). Theme texts and season sets: the app has no season layer yet (it needs an admin setting, SF23), so nothing is switched on. (#207)
- kern 0.16.0 (#199, #202, ADR 0014): one version step over 0.15.0 and 0.16.0, no breaking change. Integrity `sha512-v1bdg9Y8…GiZQKbQ==` and sha256 `90801e25…6e78` checked against the release notes and the attached `.sha256`/`.sha512`; the license gate and `THIRD-PARTY.md` follow the lockfile. 0.15.0 and 0.16.0 bring what the follow-ups need: `--k-bg-stage`, `Sticker`/`Mascot` with `stage`, the theme texts catalogue and the season sets (#199 part 2a), and `th scope=row`, a visually hidden column header and `colspan` for `Table` (kern#198 to #200), `ColorPicker field={false}` (kern#201) and `Navbar actionsInMenu` (kern#202) for #202. No size budget changes. (#206)
- Cron tool: the time zone list (about 420 names) is kern's `Combobox` (#202, ADR 0014): search by typing, texts from the catalogues, an empty field asks for a zone and keeps the zone in use, the browser's own zone is always offered. The `cron` budget goes from 19 to 24 KiB for the combobox (`docs/PERFORMANCE.md`). (#205)
- npm minor and patch group (#168: prettier 3.10.1, prettier-plugin-svelte 4.2.0, svelte 5.58.0, vitest 5.1.1, typescript-eslint 8.73.0 and three more): the new plugin puts an element's content on its own lines, so 15 Svelte files are reformatted (Svelte 5 trims that whitespace, no markup change), and the `pdf-split` script budget goes from 24 to 28 KiB by the rule in `docs/PERFORMANCE.md` (CI measured 24608 B, 32 B over); `docs/THIRD-PARTY.md` is regenerated. (#168)
- kern is the design source (#199, [ADR 0016](docs/adr/0016-kern-is-the-design-source.md), part 1, #201): the app takes its colours, fonts, spacing and control sizes from kern's `--k-*` tokens (`code` theme) instead of a generated `tokens.css` and its own copies (`--bg`, `--mut`, `--pink`, `--space-16`, `--control-h`, ...); the values are the same, so the look does not change. The only app-local token left is `--sc-stage` (the violet panel behind the mascot, waiting for kern#188). The contrast test reads the values from the installed kern theme and keeps every pair at its bar; a new test resolves every `var(--...)` of the sources to a kern or `--sc-*` token. `docs/design/` and the design PDF are a frozen reference to orient on, with a banner in its README and no rebuild duty. The art, season sets and theme texts follow when kern ships them (kern#181).
- Migration to kern finished (#121, ADR 0014 final addendum): everything in `src/ui` and every app-local candidate is kern's, the addendum lists what stays local and why, and the pieces that are still plain markup although kern has a counterpart (result tables, the time zone list, the colour input, the phone menu) are the follow-up #202. Comments that said "until the freeze lifts" now point to it. (#203)
- Reorder list and page grid from kern (#121, ADR 0014): the merge tool's file list is kern's `SortableList` and `src/pdf/PageGrid.svelte` is a thin wrapper around kern's `SelectGrid` (page ids and a `Set` mapped to kern's keys, the thumbnail on a canvas, the page number, texts from the catalogue; new key `pdf.pages.reorderHint` for the screen reader hint of the Alt+arrow move). `ReorderList.svelte` and `grid-nav.ts` with their tests are gone (kern's `tests/dom/sortablelist.test.ts`, `selectgrid.test.ts`, `tests/unit/reorder.test.ts` cover the same cases); behaviour, announcements, worker pools and thumbnails are untouched. kern's list buttons are ghost buttons (no border). Deleting every page works: kern 0.14.0 fixed kern#175 (SelectGrid threw when its last item went away), which this package filed. (#195)
- Status lines from kern (#121, ADR 0014): every tool's result line (`tone="ok"`, green as designed) and error line is kern's `StatusMessage` (`ToolStatus` is gone), and so are the two regions of `src/pdf/LiveStatus.svelte`. The tool tests and e2e specs find the lines by role plus the attribute `data-tool-status` instead of the old `.tool-status` class (kern's field errors are `role="alert"` as well); an e2e check covers the green and the pink. (#194)
- kern 0.14.0 (#121, ADR 0014): `TileGrid` closes its left edge (kern#172, BREAKING; the tools page and the gallery have free space on the left, so nothing to set), `StatusMessage` takes `tone="ok"` (kern#173) and `SelectGrid` survives its last item going away (kern#175); the workarounds for the last two land with the pull requests that carry those components. (#198)
- Stickers from kern (#121, ADR 0014): `Sticker.svelte` is kern's `Mascot` with code art (`tool-stickers/sticker-<name>`, still, decorative); the pixel grid is kern's `CODE_ART`, the SVG files stay in `docs/design/prototypes`. Every art pixel is now a whole number of CSS pixels (the nearest scale to the old 48 px height, so a sticker is 44 to 50 px high instead of a blurred 48); a test checks kern's grid against the viewBox of each design file. (#196)
- kern 0.13.4 (#121, ADR 0014): the copy buttons show the short word "Copy" and the download buttons "Download" again (the design) while the tool's longer label stays their accessible name (kern#166 `accessibleLabel`); the gallery's code block names its copy button "Copy deploy command" (kern#168 `copyAccessibleLabel`). New keys `tool.copy` and `tool.download`; a test checks in both languages that every such name contains the visible word (WCAG 2.5.3). Also picks up the pill-tabs overflow fix of 0.13.2 (kern#159). (#193)
- kern 0.13.1 (#121, ADR 0014): `data-theme="code"` is on `<html>` again (kern#144: the root now keeps the reader's default font size), the app's `body[data-theme] { line-height: normal }` override is gone (kern#145: the Code theme's line height is `normal`), and the unnamed `<section>` around the search `Modal` is gone (kern#154: the title row and footer are `role="none"`; a test proves one banner and one contentinfo while the dialog is open). Integrity `sha512-rIYdKKJ3…G4+jUw==` checked against the release notes and the attached `.sha256`/`.sha512`. (#183)
- App-local building blocks from kern (#121, ADR 0014): the shell uses kern's `SkipLink`, `LiveAnnouncer` + `announce()` and `OnlineStatus` (`bind:online`; the offline notice is announced through the page's live region, and "Connection is back" is announced when the connection returns, new catalogue key `offline.back`), the tools use kern's `VisuallyHidden`, `CopyButton` and `DownloadButton`/`saveBlob`/`saveText` (all texts come from the catalogues; `src/app/CopyButton.svelte` and `DownloadButton.svelte` only pass them and keep the toast that confirms a copy). `SkipLink.svelte`, `LiveAnnouncer.svelte`, `announcer.svelte.ts`, `online.svelte.ts`, `OfflineNotice.svelte`, `clipboard.ts`, `download.ts`, the four `.visually-hidden` rules and their tests go; the tests that checked a download now read the file behind the clicked link (`tests/download-capture.ts`). Accepted differences: the copy button is an icon button (the accessible name stays "Copy HEX", the icon turns into a check mark), the copy button falls back to a hidden text area where the Clipboard API is refused, and a download button shows an icon and says "Download started" / "Could not save the file." (new keys `tool.downloadStarted`, `tool.downloadFailed`). Still local until the operator decides: `ToolStatus`, `ReorderList`, `PageGrid`, `Sticker`. (#187)
- Mascots from kern (#121, ADR 0014): kern's `Mascot`, cast and motion constants replace `Mascot.svelte`, `mascots.ts` and `motion.ts`; the art stays the design's SVG files (`src/app/mascots.ts` passes their URLs), the benchmark takes kern's grid and bob. (#178)
- Buttons from kern (#121, ADR 0014): every button and link button is kern's `Button` (`secondary` for the old ghost, `sm` for compact, `<Button href>` for links); `Button`, `LinkButton`, `button-classes.ts`, `button.css` and their test go. (#179)
- File drop zone and toasts from kern (#121, ADR 0014): the file tools use kern's `FileDrop` in `dispatch` mode (refused files still reported by each tool), and the shell shows notifications in kern's `Toaster` at the bottom left; `FileDropzone`, `accept.ts`, `ToastRegion`, the toast store and their tests go. (#177)
- Dialogs from kern (#121, ADR 0014): the search dialog and the gallery use kern's `Modal` (the design's dialog look, page scroll locked while open); `Dialog.svelte` and its tests go. kern#154 (the Modal's header is a second banner landmark) is worked around with an unnamed `<section>` until kern fixes it. (#175)
- Tabs from kern (#121, ADR 0014): the tools page's category links and the gallery use kern's `TabLinks` and `Tabs`; the app's own tabs, their stylesheet, keyboard helper and tests go (kern 0.13.1 no longer gives the tab strip an extra Tab stop in Firefox, kern#153; the lists are `readonly`, kern#142). (#173)
- Fields from kern (#121, ADR 0014): every tool, the search dialog and the gallery use kern's `Input` and `Select` (hints stay under errors with `keepHint`); the keyboard gate counts a focus ring drawn on a field's wrapper by a `:focus` rule. kern's field errors are `role="alert"`; the fields whose error the tool already says in its own status region (cron, hash, colour, subnet, timestamp, units, URL, user-agent) pass `announce={false}` (kern#148), so a screen reader hears each error once, and a test proves it. (#174)
- Checkbox and multi-line field from kern (#121, ADR 0014): every tool and the gallery use kern's `Checkbox` (the box is its own hit target, so `check()` works; kern#150) and `Textarea` (aligned to the Code field tokens; kern#149); `src/app/TextArea.svelte`, `src/ui/Checkbox.svelte`, `field.css`, `field-ids.ts` and their tests go, and with them `src/ui` is empty. Accepted difference: a one-row text area is 48.5 px high (kern) instead of 52 px (ADR 0014); the two text areas whose error the tool says itself (MAC address, subnet list) pass `announce={false}`. (#185)
- Base components from kern (#121, ADR 0014), first batch: `Card`, `Tile`, `TileGrid`, `CodeBlock` and `Progress` (bare bar with `hideLabel`, the label stays its accessible name) replace the app's own copies, which go together with their tests. (#172)
- CI: `claude-review` is now a tiered Claude review. Agents with pinned models in
  `.claude/agents/review-*.md`: haiku triage, sonnet CLAUDE.md and documentation
  checks, two opus bug hunters, an opus security reviewer after Anthropic's
  `/security-review`, and an opus validator per finding; Sonnet only orchestrates
  and posts. Replaces the code-review plugin run (#155).
- Writes to the settings groups need the permission `admin:settings:write` (an admin session or
  a token with that scope owned by an admin) instead of the interim admin-session check; `403`
  is now documented for them and the `detail` of `401` and `403` names the permission. Reads of
  settings groups stay public. (#139)
- `docs/SPEC.md`: section 10 rewritten for ADR 0010 (API-first, resources and write
  semantics, zones and settings as resources, tokens and service accounts, CLI parity and exit
  codes, declarative configuration, bootstrap, Ansible and OpenTofu); sections 5.2, 6, 9, 11
  and 16 follow it. (#126)
- `docs/SPEC.md`: section 5 rewritten for the zone model of ADR 0009 (app address, zones with
  per-zone settings, per-site visibility, listeners and split-horizon DNS, shared-domain
  isolation); sections 4, 6, 8.3, 8.5, 9, 10, 14 and 16 follow it. ADR 0002 and ADR 0005 are
  partly superseded by ADR 0009; the ADR index gains the status `Partly superseded`. (#125)
- `CLAUDE.md`: new section "Instance-neutral (open source)": no operator-specific domains, hosts, IPs or addresses anywhere in the repo, examples only with RFC 2606/6761 names and documentation IP ranges; the Claude review flags violations. (#115)
- Dependabot ignores semver-major `@types/node` updates in `/web`; the types follow the Node major
  in `web/.nvmrc` and are bumped by hand with it. (#109)
- `docs/SPEC.md` draft 0.3: backend in Rust (`axum`, SQLite) instead of
  Node.js/Fastify; new minimal `edge` process as the only stuffcloud code the
  internet reaches (site password, burn-after-reading, reports); shared `core`
  crate; OpenAPI-generated frontend client; standalone CLI binaries; hardened
  containers; subdomain and path rules spelled out; section 14 rewritten as a
  test strategy that errs on the side of too many tests. (#101)
- `ci.yml`: `build` is now an aggregate over fmt, clippy, tests (debug and
  release), rustdoc, coverage (95 % floor), mutation testing, a short fuzz run per
  target, cargo-deny and the repository checks. `dependabot.yml` enables cargo
  for the workspace and `fuzz/`. CLAUDE.md, README, CONTRIBUTING, the PR template
  and the ruleset README describe the new pipeline. (#101)
- `design-pdf.yml` pushes with a write deploy key (secret `DESIGN_PDF_DEPLOY_KEY`),
  so every required check including `claude-review` runs on the rebuilt commit.
  Without the secret it falls back to the workflow token and dispatches `ci.yml`,
  `workflow-lint.yml` and `secret-scan.yml` for the commit; only `claude-review`
  then needs a follow-up push. (#93, #94)
- Project placeholders filled in and `claude-review` added to the required checks of
  the ruleset. (#2)
- `docs/TEMPLATE-SETUP.md`, README and ruleset README: runner decisions of
  2026-11-04 (D1: hosted runners are the default, the own runner on CT121 only for
  private homelab jobs or as fallback; D2: hosted minutes for private repos are
  available; D6: workflows are copied per repo, no central reusable workflows).
- `claude-code-review.yml`: the orchestrator model is the alias `sonnet` instead of the pinned ID `claude-sonnet-5-5`, so it follows the current Sonnet like the agents under `.claude/agents/`.
- The full StrykerJS run (`web-mutants-full` in `deep-tests.yml`, #162, ADR 0007 addendum) runs every night now: the last survivor
  of the progress list is closed, so the `if:` that kept it on demand is gone and CONTRIBUTING.md, the ADR addendum and SPEC 14 say
  so. A red night is a mutant that a changed test or helper let live; it is treated like a red PR. (#251)

### Removed
- Design PDF enforcement (#199, #201): the "Design PDF is current" CI step, `source_hash.py` and `pdf-source.sha256`, the "Rebuild design PDF" workflow (`design-pdf.yml`; the Actions secret `DESIGN_PDF_DEPLOY_KEY` and its deploy key can be deleted), the PR template box and the CLAUDE.md and CONTRIBUTING rules, plus the PDF build tooling `docs/design/tools/pdf/` (a frozen PDF needs no builder; git history keeps it). `pnpm tokens`, `pnpm tokens:check`, `scripts/tokens.ts`, `scripts/gen-tokens.ts` and the generated `src/styles/tokens.css`.

### Fixed
- Security (API tokens, #300, #306, #323, [ADR 0023](docs/adr/0023-api-tokens.md) addendum): (1) **guessed API tokens are throttled per client address** (20 free, then 1 second doubling up to 1 minute, 429 `too-many-requests`, metric reason `token_guesses`), and a stranger cannot lock out the **valid tokens behind the same address** with it: they are recognised by their hashes, read at most once a second, and still looked up on every request; (2) a **full pace table no longer admits requests uncounted** (the tokens without a place share one pace) and is searched for idle tokens at most once a second instead of on every request; (3) **expired tokens no longer count against the limit of 100**; (4) a **stored scope this version does not know** (after a rollback) grants nothing instead of breaking every list and the revocation, and the next change or rotation of the token removes it; (5) a **failed write of the last use** no longer refuses a valid token; (6) the **bootstrap token's file**: secret files are read up to 4096 bytes, a file that group or others can access gets a warning, a missing file stops only the first start, and the example secret of the API documentation, counting bytes and a repeated half are refused; (7) the subset rule of tokens exists once in `core`; that a token may revoke broader tokens of its account is documented as intended, and a test pins that audit actors are compared as a whole. (#333)
- Image editor follow-ups (#279, [ADR 0019](docs/adr/0019-image-editing.md) addendum): (1) on a device with a touch screen **a swipe over the preview scrolls the page**; the crop frame takes a finger only after "Move the frame by touch" is ticked (off by default), a mouse or a pen drags it at once as before, and the presets and number fields work without a drag; (2) **every turn and flip is announced with where the picture stands** ("Rotated right. Now turned 90° clockwise.", German too), so pressing a button twice never gives the same text, which some screen readers do not read again; (3) **two large pictures are no longer edited at the same time**: what runs at once is limited to 50 megapixels together, measured at 552 to 778 MiB instead of 1085 to 1125 MiB for two 50 MP edits (about 9 s instead of 5 s; two pictures of 25 MP still run side by side; `perf/image-memory.ts`, docs/PERFORMANCE.md); (4) the place of the preview is kept while it is drawn: it used to push the buttons down when it arrived, and a button pressed at that moment lost its click. Budget of `image-edit` 39 to 41 KiB. (#332)
- Security (sessions and passwords, #327, [ADR 0005](docs/adr/0005-auth-model.md) addendum): (1) a **request whose session or API token ends while it runs writes nothing** and gets 401: every write transaction looks the credential up again (the id and the token that was presented), for every route, idempotent writes and dry runs included; before, a client that held back the end of its body could still create tokens, invitations or reset links or change settings after a reset or a logout; (2) a **password change no longer overwrites the password a reset or another change stored meanwhile** (401), an error of the server while it reads the account is no failed attempt any more, and a cancelled check still is; (3) a **step-up** counts only for the password that is stored when it is written; (4) **more unlisted proxies are recognised** (no exemption from the account rule, and the warning): one with a public address, a listed proxy that sends no usable `X-Forwarded-For`, and an unlisted one in front of a listed one; (5) the requests, records and answers that hold a password, its hash or a link print none of it in `Debug`. (#330)
- Security (second factor, #305, [ADR 0027](docs/adr/0027-throttle-count-of-a-session.md), [ADR 0020](docs/adr/0020-second-factor-and-step-up.md) addendum): (1) **failed logins of strangers no longer hold back a person who is logged in**: a step-up, the confirmation of an authenticator and a password change have a throttle count of their own per account (same numbers, no exempt address), so a stolen session still gets no more than the guesses of the account rule, and the cap of 10 wrong codes in 24 hours is unchanged; (2) the answers of the second login step and of a step-up say **how many recovery codes are left** when one was used (`recovery_codes_remaining`); (3) the use of the code and the **new session are one transaction**: an error of the server no longer burns the code or counts as a wrong attempt; (4) the requests and answers that carry a secret, a code, a challenge or a CSRF token print none of it in `Debug`; (5) a step-up **after the clock was set back** works instead of answering 500 with the session tokens already changed; (6) a session that ends during a step-up gets the same 401 text as everywhere. (#329)
- Security (login and accounts, #307, [ADR 0005](docs/adr/0005-auth-model.md) addendum): (1) a **login whose password check overlaps a password reset or change starts nothing**: the login's write is one transaction that first compares the stored hash with the one the password was checked against, so it neither starts a session (or opens a second-factor challenge) for the old password nor writes a new hash of the old password over the new one (it gets the 401 of a wrong password); the second login step starts its session only while the password it read before the code check is unchanged; (2) the **Argon2 concurrency bound holds against cancelled requests**: the hashing slot moves into the blocking job and is returned when the hash ends, so a client that hangs up (or an HTTP/2 stream reset, or the time limit) no longer frees it while the hash runs; (3) a reset link records its **origin** (migration `0010`, `password_resets.origin`: `operator`, `admin`, `self`): a **promotion to admin deletes the account's link** unless the operator issued it, and a link is **redeemed for an admin account only when the operator issued it**; (4) the **operator's `reset-link` can no longer be voided by an anonymous request** after the cool-down (only the owner's own link is replaced); (5) a private or loopback peer that sends forwarding headers but is **missing from a non-empty `STUFFCLOUD_TRUSTED_PROXIES`** is treated as an unlisted proxy (no exemption, the warning, whose text now reads "does not list"); (6) a login purges only its own account's expired sessions, through the account's index, instead of scanning every session under the write lock (the periodic purge takes the rest); (7) the password change and the step-up read the password by the account's id (a login name stored under older rules made them 500); `crates/db` uses the shared `HOUR_MS`. ADR 0005 notes on when an expired cookie is cleared and which logout replaces a dead one. (#321)
- PDF tools (rotate, delete, reorder and split, #325): a click on a page was lost when the page's picture arrived between press and release. The placeholder and the picture were two elements,
  and a browser fires no `click` when the element under the pointer is replaced while the button is down, so the page got the focus but was not selected. Both are one canvas now. Found as a
  flaky Firefox run; an end-to-end test for each tool holds the pictures back and lets them arrive during the click, in Chromium and Firefox. (#326)
- Security (settings and tokens, #320, [ADR 0026](docs/adr/0026-step-up-for-mail-and-sign-up-settings.md), [ADR 0025](docs/adr/0025-step-up-for-admin-reset-links.md) addendum): (1) `PUT` and `DELETE` of the settings groups **`smtp` and `signup` need a browser session with a fresh step-up** (`admin:settings:write` with step-up), never an API token: a token with `admin:settings:write` could point the mail server at its own host, ask for the reset mail of a person and redeem the link, a lasting session from a token, or open registration; ADR 0026 supersedes decision 1 of ADR 0015 in part and its "no escalation" reasoning; permissions document, OpenAPI 403 texts, matrix test and an end-to-end test "a token cannot redirect reset mail"; (2) a token grants, changes and rotates only within its **owner's role as stored when the write runs** (read with the token in the same transaction), not the role taken at authentication; (3) **lowering a role** (service account or person) revokes in the same transaction every token that the account's tokens made beyond what they may do under the new role, with what those made, also for other accounts (property test); (4) revoking or rotating a token, revoking all tokens of an account and every cascade also **revoke the unredeemed invitations those tokens created**, each audited. (#322)
- Security (API tokens, #317, [ADR 0025](docs/adr/0025-step-up-for-admin-reset-links.md) addendum): (1) a token **changes or rotates only itself and the tokens it made** (directly or through others), also through the admin routes; before, a token with `tokens:write` (or `admin:tokens:write`) could rotate its own parent or any token of the account (or a service account) that lay within it, get its secret and so escape the cascading revocation of #299, and change such a token through `PUT`. Now 403 `forbidden` ("a token changes or rotates only itself and the tokens it made"), checked in the write's transaction; (2) the request carries the hash of the token's secret, and every create, change and rotation by a token selects it by id and that hash in the transaction: a token revoked, rotated or expired while its request ran writes nothing (401), and a token narrowed meanwhile grants or rotates nothing beyond what it holds then (403); (3) the audit row of a reset link names the actor of the request instead of a hard-wired session; (4) invitations by an admin's token stay allowed, accepted explicitly in the ADR (role `user` only, revocable, the token is audited). (#319)
- Security (sessions, #308): an answer that sets the session cookie (a login, a registration, the second login step, a rotation) is no longer followed by the middleware's clear of a stale cookie, which deleted the new session at once (a browser applies `Set-Cookie` in order), and a well-formed session token that names no session is no longer cleared, so a request still in flight with the old token after a step-up, confirming or switching off the authenticator app or a new login cannot delete the new cookie (a browser deletes by name). A malformed or ambiguous cookie and an expired session are still cleared when nothing replaces them ([ADR 0005](docs/adr/0005-auth-model.md) addendum). (#318)
- Tests: the `image-background` segmenter test compares the runtime's bytes by identity instead of element by element, so it no longer times out on a loaded runner (2.6 s to 18 ms; #304). (#316)
- Security (API tokens, #299, [ADR 0023](docs/adr/0023-api-tokens.md) addendum): (1) the audit log names the **credential** of every write, `user:<id>/session` or `user:<id>/token:<id>`, so a leaked token is traceable and a person's writes differ from those of their tokens; (2) a token records the token that made it (`meta.issued_by`, migration 0009), and **revoking, rotating or narrowing it revokes what it made** (children that no longer lie within it, with their descendants; listed as `cascaded`, a dry run lists them, a rotation keeps the token itself); (3) new `DELETE /api/v1/tokens`, `DELETE /api/v1/admin/users/{login}/tokens` and `stuffcloud-app token revoke-all <login>` revoke **every token of an account** with what they made; redeeming a password reset does it too, and "log out everywhere" does with `?revoke_tokens=true` (a password change leaves the tokens alone); (4) the **reset link of an account needs a browser session with a fresh step-up** (`admin:users:write`), an API token is refused, whatever its scope ([ADR 0025](docs/adr/0025-step-up-for-admin-reset-links.md), which supersedes decision 10 of ADR 0020 in part). (#302)
- Security (second factor, #289, [ADR 0020](docs/adr/0020-second-factor-and-step-up.md) addendum): (1) a **rolling cap on wrong codes of the authenticator app**: at most 10 in any 24 hours, however often the owner logs in in between (every right second factor reset the count in a row, so more logins gave a guesser who holds the password more guesses: 3 logins a day about 40 guesses a day, 4.5 % a year; now 10 a day, 1.1 % a year, for every rhythm). Persistent (new table `second_factor_failures`, migration `0007`, at most 10 rows per credential, removed with it), not cleared by a right code, a password change or a restart; at the cap no code is checked and the answer is the `429 too-many-requests` of a pause with `Retry-After` until the oldest wrong code is a day old (the metric `second_factor_blocked`, the address failure and the unsampled audit event of every wrong code are the existing ones); recovery codes are never held back and not counted in the window; `stuffcloud-app 2fa-status` shows the window. The ADR's bound is corrected (a table by the owner's rhythm) and the decaying long-term counter decided again. (2) `redeem_recovery` accepts a code only when its `UPDATE` changed exactly one row. (3) The crypto gate (`scripts/ci/check_crypto.py`) also finds ring's `SHA1_FOR_LEGACY_USE_ONLY` constants (digest, HMAC, HKDF, RSA signatures) and `PBKDF2_HMAC_SHA1`. ADR notes: the umask reasoning, the attribution of the salt-length test, the state endpoint and a read token; the doc link of `files.rs` points to `docs/SPEC.md` section 11. (#290)
- Security (second factor, #284, [ADR 0020](docs/adr/0020-second-factor-and-step-up.md) addendum): (1) a password change, a password reset and a change of role end the account's open sign-in challenges, so a code phished for the old password finishes no login; (2) a pending authenticator **expires after 15 minutes** and can be confirmed only by the session that started it (`409 conflict` otherwise; migration `0006`, `credentials.enrolment_session_id`; `POST /api/v1/account/totp` answers with `expires_at`; an expired one reads as `off` and the purge deletes it); (3) the database file and its `-wal` and `-shm` are created and kept at mode 0600 on Unix, and `serve` warns for every file that stays readable by group or others (docs/SPEC.md section 11); (4) `deny.toml` bans `sha1` outside `stuffcloud-core` and the legacy hash crates `sha-1`, `sha1_smol`, `md5`, `md-5`, `md4`, so a renamed dependency cannot bypass the crypto gate; (5) `GET /api/v1/account/second-factor` shows `failed_attempts` and `last_failed_at` (OpenAPI, TypeScript client; `2fa-status` showed them already); (6) a second step or step-up that was not checked because the app is paused or locked costs the client address one failure (it was refunded, which left an unthrottled loop of write transactions to anybody with a valid challenge); (7) recovery codes are stored with a random 16-byte salt of their own (migration `0006`, `recovery_codes.salt`; codes made before keep working until used or replaced, the owner can regenerate); the ADR addendum states that the 6 in 10^5 bound of the lock is per cycle (worst case about 1.8 % a year for an attacker who goes unnoticed for a year), names the NIST SP 800-63B revisions (rev. 3 section 5.2.2, rev. 4 section 3.2.2), explains why the challenge is not bound to the client, why recovery codes are salted and not stretched, and why a decaying long-term counter is not added. A test runs migrations `0005` and `0006` on an existing version 4 database with credential rows. (#288)
- Security (second factor, #282, #283, [ADR 0020](docs/adr/0020-second-factor-and-step-up.md) addendum): (1) the session is **rotated** when its privilege changes: a step-up (`POST /api/v1/auth/step-up`), the confirmation of an authenticator (`POST /api/v1/account/totp/confirm`) and switching it off (`DELETE /api/v1/account/totp`) store new session and CSRF tokens in the transaction that makes the change, set the new cookies and return the new CSRF token as `csrf_token` in the body (new response types `TotpConfirmed` and `RotatedSession`, `StepUpState` gains the field; `DELETE /api/v1/account/totp` answers `200` with that body instead of `204`), so a copy of the old token is `401` from then on and never profits from the step-up; (2) wrong second-factor codes in a row are **counted for good** per account (migration `0005`, `credentials.failed_attempts` and `last_failed_at`): only a right code or recovery code resets the count, not a right password and not a restart; after 5 wrong codes the authenticator app is paused (`429` with `Retry-After`, 1 minute doubling to 6 hours), at 20 it is locked (`403 second-factor-locked`, [problems.md](docs/api/problems.md#second-factor-locked)) until a recovery code is used or the operator runs `2fa-reset`; recovery codes are never held back; only somebody who holds the password can raise the count; the limit is a fifth of the 100 of NIST SP 800-63B 5.2.2, with the numbers in the ADR addendum. Every wrong code is the unsampled audit event `login.second_factor_failed` (`step_up.second_factor_failed`, and `second_factor.locked` for the lock), the metric `stuffcloud_auth_rejections_total` has the reasons `second_factor_failed` and `second_factor_blocked`, the owner gets a German and English mail at the 6th wrong code and at the lock when a mailer is configured (no link, code or secret; nothing changes without one), and `stuffcloud-app 2fa-status` shows the count and whether the app is paused or locked. (#286)
- rustls 0.23.48 deprecates `rustls::crypto::ring::default_provider()` (no post-quantum key exchange), which failed `clippy -D warnings` in the fake SMTP server of the mail tests (#276, #272): the server now builds its `ServerConfig` with `ServerConfig::builder()`, i.e. with the provider the crate features name, the same one `lettre` uses for the client; no `#[allow(deprecated)]`. The product keeps `ring` on purpose (nothing in it calls the deprecated function; `aws-lc-rs` is postponed to #277); [ADR 0015](docs/adr/0015-optional-mailer.md) addendum records the reasons and the residual risk (no post-quantum key exchange on the SMTP hop). With it `lettre` 0.11.24 -> 0.11.26 (security release: SMTP command and header injection, addresses, TLS URL parameters; the floor in `Cargo.toml` is raised), `rustls` 0.23.46 -> 0.23.48, `email-encoding` 0.4.3 -> 0.4.4 and `sha2` 0.11.1 -> 0.11.3, and `docs/THIRD-PARTY.md` regenerated; this supersedes Dependabot's #272. (#278)
- Flaky tests that assert on a captured log (#262): `tracing` caches per call site whether anyone listens and takes the answer from the subscriber of the thread that reaches the call site first while one scoped subscriber is registered, so a mail test without a capture could hide the retry lines from `a_transient_failure_is_retried_and_the_log_names_no_one`. Every mail test that starts the delivery worker now has a capture (the test helper asks for it), the `telemetry` tests log through call sites of their own, and `crates/app/tests/callsite_interest.rs` pins the behaviour. Test code only. (#263)
- `minimatch` 11.0.8 -> 11.0.11, 10.2.6 -> 11.0.11 and `qs` 6.15.1 -> 6.17.1 in `web/pnpm-lock.yaml`: GHSA-g3hv-75wg-m249, GHSA-c859-jr93-m5j4, GHSA-3924-r96c-gp9w (minimatch) and GHSA-q8mj-m7cp-5q26, GHSA-4mjr-xmp4-gh2g, GHSA-x5fp-wj9c-mxmx, GHSA-6pq8-jhm2-2vcw (qs). Dev tooling only (ESLint, Lighthouse, StrykerJS), nothing in the app bundle; two `overrides` in `web/pnpm-workspace.yaml` limited to the vulnerable ranges lift what StrykerJS pins. (#261)
- `serde` and its two companions 1.0.229 -> 1.0.230 and `serde_json` 1.0.154 -> 1.0.157 in `Cargo.lock` and `fuzz/Cargo.lock`: RUSTSEC-2026-0649, -0650 and -0659 (serde_json) and the yanked serde 1.0.229 made `cargo deny` (job `supply-chain`, and with it `build`) fail on `main` and on every PR. No code change. (#256)
- `pin-project-lite` 0.2.17 -> 0.2.19 in `Cargo.lock`: 0.2.17 was yanked, which made `cargo deny` (job `supply-chain`) fail on every PR. No code change. (#218)
- Test `mail::tests::a_transient_failure_is_retried_and_the_log_names_no_one` waits for the `sent` counter as well as the recorded mail (the transport stores the mail before the worker counts it), the same race as the one in #208. (#212)
- Test `mail::tests::a_rejection_is_final_at_once` waits for the "mail given up" log line as well as the counter: the worker counts a failure before it logs it, so the test failed about every other CI run. (#208)
- The tools page lays its tiles out in a grid again: `.page > div { align-self: flex-start }` shrank kern's tile grid (inline-size containment) to a few pixels, one letter per line; the grid now stretches. An e2e check covers it. (#196)
- Hash tool tests: the length field of the SHA padding is a pure function tested on both sides of the 32-bit boundary instead of an end-to-end hash of 528 MiB that ran into its 120 s timeout on busy CI runners and failed `web (test)` on every pull request. (#170)
- **Nightly deep tests green again (#163).** Miri reported 18 leaks from a test helper in
  `core::cookie` that leaked every header on purpose; it now takes the `'static` literals it is
  given. The beta toolchain (1.101) adds lints that would break the build on the next stable:
  `chunks_exact` with a constant size is now `as_chunks` (`core::token`, `core::client_ip`; the
  unreachable odd-length branch in `Token::parse` is gone with it), `fetch_update` is
  `try_update`, and `assert!(x.is_empty())` in tests is `assert_eq!`/`assert_ne!`, which shows
  the value on failure. No check was relaxed.
- **Login throttles hold under parallel requests and behind a proxy (#145, #146, #147; #150).**
  Attempts are reserved before the password check, so a burst of parallel logins or password
  changes gets exactly the free failures plus one check per key instead of one check per
  request; the Argon2 queue is bounded (beyond 8 waiting requests per slot or 5 seconds: 429
  "busy", not counted). An account is counted under all its names (login name and address share
  10 free failures; the refusal is the usual 401). With an empty `STUFFCLOUD_TRUSTED_PROXIES` a
  private or loopback peer is treated as an unlisted proxy: no address is exempt from the
  account rule, and forwarding headers log a warning once an hour; `compose.dev.yml` now lists its
  network and the dev-stack smoke test proves per-client throttling through Caddy. Full throttle
  tables drop stale keys and the fewest failures first (never a running attempt, never by one
  key per insert), are swept every 10 minutes, and known addresses are capped per account. A
  password change deletes an open reset link, Argon2 parameters below OWASP's minimum pairs stop
  the start, and reset links for admin accounts come only from `stuffcloud-app reset-link`.
- Auth hardening after the security review of A-02 (#134 to #137): only a well-formed
  `Authorization: Bearer` header skips the Origin and CSRF checks, another scheme (`Basic`,
  `Digest`, `Negotiate`, ...) is ignored and a malformed `Bearer` header or several
  `Authorization` headers answer 401; `GET /api/v1/auth/session` binds a new CSRF token only for
  same-origin requests (`Sec-Fetch-Site`), session lookups of unknown or fresh sessions no
  longer take the write lock, refused requests are counted in
  `stuffcloud_auth_rejections_total{reason}` and logged at most once per 10 seconds, and the
  typed client repeats a write once with a fresh token (`refreshCsrfToken`); `HostCookie::set`
  and `clear` return a `SetCookie` that is the only value `append_cookie` takes;
  `scripts/ci/check_cookies.py` scans every Rust file (tests, `build.rs`, fuzz targets), escaped
  and `concat!`-ed names, cookie libraries, `Cargo.toml`, Caddy files and `web/`
  (`document.cookie`), each bypass with a failing fixture; an `Origin` port with a leading zero
  is refused; the ADR 0005 addendum documents the accepted residual risks (cookie tossing logs a
  user out, timeouts need a correct clock). New fuzz target `authorization`. (#138)
- `web/`: the indeterminate `Progress` bar animates `transform` only (stripes on a child one
  stripe period wider than the bar, moved by `translateX` in four steps) instead of
  `background-position`, so it no longer restyles and repaints at every display frame; style recalculations on
  the gallery page drop from about 350 to 2 to 4 per 2 s. Reduced motion and forced colours are
  unchanged; tests assert the transform-only keyframes. `bench/run.ts verify` now also reports style
  recalculation time and main-thread task time. (#124)
- Field borders (input, select, textarea, search and code cells) now reach 3:1 against the page
  background (WCAG 2.2 AA 1.4.11): new design token `--field-border` (`#6c6c76`, 3.7:1 on `--bg`,
  was `--line2` `#3a3a42` at 1.7:1) in `docs/design/prototypes/stuff.css`, the mockups, the token table
  and the design PDF; `web/` takes it through the generated `tokens.css`. The contrast test now
  covers field borders and fails when a field or a mockup control falls back to the hairline. 
  (#123, SF8)
- `SECURITY.md`: personal e-mail address removed. (#74)
- Mockups: Mochi redrawn as a cream cat, Ember's ears made symmetric, Waddle
  redrawn with friendlier eyes. (#77, #79)
- Mobile: stacked form rows no longer get a fixed height. (#86)
- `claude.yml`: the job only starts for `@claude` mentions from an `OWNER`,
  `MEMBER` or `COLLABORATOR` (job-level `author_association` gate), so drive-by
  mentions on a public repo cannot start a run. The action's own write-permission
  check remains as the second layer.
- `claude.yml`: explicit `claude_args` tool allowlist
  (`--allowedTools Skill,Bash,Read,Edit,Write,Grep,Glob`) instead of the action's
  unrestricted default; documented in `docs/TEMPLATE-SETUP.md`.
- Nightly `beta` job red again since 2026-11-27: the beta clippy (1.101) lint `assert_is_empty` flags `assert!(x.is_empty())` in the tests of the mail and app crates (`crates/mail/src/transport.rs`, `crates/mail/tests/transport/{smtp,tls}.rs`, `crates/app/src/mail.rs`, `crates/app/tests/integration/mail.rs`), which arrived after #163 fixed the same lint elsewhere; they are `assert_eq!(x, Vec::<T>::new())` now, which shows the value on failure. No check is relaxed. (#253)

### Changed
- `claude-code-review.yml` replaced by the hardened nagellacke version
  (`--comment`, inline-comment allowlist, `--disallowedTools`, concurrency group,
  execution-log artifact, fail-on-findings). Both Claude workflows now skip
  green when `CLAUDE_CODE_OAUTH_TOKEN` is not set instead of failing red.
- All actions pinned by commit SHA.
