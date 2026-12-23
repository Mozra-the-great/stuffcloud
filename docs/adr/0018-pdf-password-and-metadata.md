# ADR 0018: PDF passwords and metadata: qpdf as WebAssembly, pdf-lib for metadata

- Status: Accepted (decision 6, removing a password: addendum 2026-12-08; the Content-Security-Policy this tool
  needs, a correction of an open point: addendum 2026-12-23)
- Date: 2026-12-04
- Decided in: issue [#17](https://github.com/Mozra-the-great/stuffcloud/issues/17) (T-12),
  [SPEC 7](../SPEC.md#7-toolbox)
- Supersedes: nothing. It continues [ADR 0013](0013-pdf-tools.md) (the PDF tools), which left
  "password protection and metadata editing" as an open point and "revisit `@cantoo/pdf-lib` with
  T-12 (encryption)" as an alternative, and applies [ADR 0004](0004-client-side-tools.md) (licence
  check per version, large WASM loads lazily) to a WASM module for the first time.

## Context

T-12 asks for two things in the browser: **set and remove a PDF password** (user and owner password,
permission flags; AES-256 preferred; the output must ask for the password in at least two
independent viewers) and **edit the metadata** (title, author, subject, keywords; a strip option).
The issue names qpdf (WASM) and says to fall back to documented limits if encryption is not
feasible client-side. Files never leave the browser; a tool has a size budget in its manifest; a new
dependency needs a licence on the allow list; and hand-rolled cryptography is out of the question.

## Spike: what the options can do

Every option was tried on real files (generated with pdf-lib and qpdf, read back by pdf.js, which
shares no code with any of them, and by Poppler's `pdftotext`).

| Option | Metadata | Encrypt | Decrypt | Verdict |
|---|---|---|---|---|
| **pdf-lib 1.17.1** (in use, MIT) | Info dictionary: yes. XMP: the stream is reachable, no helper | **No** (no security handler in the library) | **No** (`ignoreEncryption` keeps strings and streams encrypted; an encrypted object stream cannot be parsed) | Right tool for metadata, cannot do passwords |
| **`@cantoo/pdf-lib` 2.11.1** (maintained fork, MIT; `tslib`, `culori`, `fflate`, `node-html-better-parser`) | yes | AES-256 / AES-128 / RC4 by an own JavaScript implementation | yes | **Rejected.** It encrypts streams only: strings in dictionaries (the Info title, author, form values, annotation text) are written in clear text and a viewer then "decrypts" them to garbage. Reproduced: `setTitle('Secret title')`, `encrypt`, `save`: the file holds `/Title <FEFF0053...>` in clear, and a load with the password reads an empty title. A file that says "encrypted" and leaks its metadata is the worst result for this tool. It would also replace the library of every other PDF tool, with 0.6 MB instead of 0.4 MB of script. |
| **Own security handler on pdf-lib and WebCrypto** | yes | feasible for AES-256 (about 300 lines: key and `U/UE/O/OE/Perms` from SHA-2 and AES-CBC, every string and stream of every object encrypted at write time) | **not feasible**: pdf-lib's parser would need a hook that decrypts objects while it reads (object streams, xref streams), which is a fork of the parser; AES-128, RC4 and MD5 (no MD5 in WebCrypto, and `check_crypto.py` forbids it) are out of reach | Rejected: a non-trivial own implementation of the PDF security handler, which the brief rules out, and it still could not remove a password |
| **qpdf 12.2.0 as WebAssembly** (`@neslinesli93/qpdf-wasm` 0.3.1: the package ISC, qpdf Apache-2.0, built from tagged sources of qpdf, zlib and libjpeg-turbo by a public Dockerfile, published with npm provenance, last release 2026-11-03) | no (Info only through JSON updates) | **AES-256 (R6)**, AES-128, RC4; all permission flags | **all** of them with the user or the owner password; keeps bookmarks, forms, everything else | **Chosen** for passwords |

Measured on the chosen module: 1 334 286 bytes raw, 439 KiB gzip (+ 16 KiB glue); a 100 MB file is
encrypted in 4.5 s and a 400 MB file in 18 s (Node, one core); a fresh instance per job starts in
about 60 ms; qpdf's native crypto (no OpenSSL) takes its random bytes from `/dev/random`, which
Emscripten maps to `crypto.getRandomValues`. Two encryptions of one file never give the same keys,
salts or IVs (tested).

## Decision

1. **Two tools.** `pdf-protect` (add a password, remove a password) runs qpdf; `pdf-metadata` (see,
   edit, strip) runs pdf-lib. They share nothing but the page helpers of `src/pdf`. A file that has a
   password is refused by the metadata tool with the existing "remove the protection first" text.
2. **qpdf is a new dependency, with its licence checked at the artifact** (`THIRD-PARTY-ASSETS.md`):
   the npm wrapper is ISC; the `.wasm` is qpdf 12.2.0 (Apache-2.0) linked with zlib (zlib licence) and
   libjpeg-turbo (BSD-3-Clause / IJG / zlib). All are on the allow list. The package has no
   dependencies and no install script. The version is exact in `package.json` and the file's SHA-256
   is in the register. A test pins the file size against the installed package, and another pins
   "12.2.0" inside the file, so an update is a decision and not an accident.
3. **Lazy, self-hosted, with progress.** The `.wasm` is a file of `/assets` (Vite `?url`). The tool
   starts a `prepare` job when it opens (not before: a test shows the home page requests no `.wasm`),
   the worker downloads the file with `src/wasm/load.ts` (one `GET` of an address on the page's own
   origin, no credentials, no redirect, no body; the size is checked against the build, so a
   truncated or substituted file is refused) and the page shows the share as a progress bar. The
   Emscripten glue fetches the file by an address and cannot be given bytes, so the downloaded bytes
   go behind a `blob:` address of the worker for that one read. The glue is bundled into the worker
   (Vite replaces its Node-only `fs`, `path` and `crypto` branches by empty stand-ins; they are dead
   in a worker). The service worker caches the file like any other asset.
4. **A fresh qpdf instance per job.** WebAssembly memory never shrinks; a new instance per job frees
   a big file when the job ends and one job never sees the files of another. The glue opens the
   standard streams in `preRun` so that qpdf's error output can be read (the exit code alone cannot
   tell "needs a password" from "damaged": qpdf exits 2 for both and writes `invalid password`).
5. **What the tool writes: AES-256, revision 6, and it checks it.** `qpdf --encrypt <open> <owner> 256`
   with every right spelled out (`--print=full|low|none`, `--extract`, `--modify-other`, `--annotate`
   and `--form` together, `--assemble`). qpdf refuses an open password with an empty owner password
   (anyone could take the owner rights): when the visitor gives no owner password, a random one is
   made (`crypto.getRandomValues`, 32 characters of 62, rejection sampling, 190 bits) and thrown
   away; such a file can have no restrictions. A restriction without an owner password is refused by
   the form and by the worker. Passwords are stored NFKC-normalised (what SASLprep, and so Acrobat,
   does to typed text), at most 127 UTF-8 bytes, without control characters. **Before the file is
   handed out it is read again**: it must ask for the open password when one was set (and not
   otherwise), open with it, report `V 5`, `R 6`, `AESv3`, the matched password and exactly the
   chosen rights; any difference is the issue `unverified` and nothing is offered. The repeat field
   for both passwords is part of the form: a typo would lock the file for good, and the page says
   there is no recovery.
6. **Removing a password** tries the password as typed, NFC and NFKC, reads the encryption report
   (JSON) and **lifts restrictions only for the owner password**: a file with rights withheld that is
   opened with the open password is refused with its own message. (Opinion, see the questions in the
   PR: the file opens freely with that password, but removing the owner's restrictions without the
   owner password is not what a password tool should do quietly. qpdf itself would not stop it.)
   The output is checked to be no longer encrypted. AES-128, RC4 and AES-256 inputs all work.
7. **Metadata** is edited in place with pdf-lib (`updateMetadata: false`: nothing is stamped), not
   rebuilt like the page tools do: pages, bookmarks and forms stay. Six fields (title, author,
   subject, keywords, created with, converted by) are written as UTF-16 text strings; an empty field
   removes the entry; the dates and other entries stay. If the file has an XMP packet it is
   **rewritten** from the fields and the dates (a viewer that prefers XMP would otherwise show the old
   title); the packet's other properties are dropped, and the page says so. Stripping removes the
   information dictionary, every `Metadata` and `PieceInfo` and `LastModified` entry in any
   dictionary, and the file ID, then **removes every object that no root reaches** (`removeUnreachable`),
   so the old values are not left in an orphaned object; a test digs the result with qpdf in QDF mode
   (object streams opened, streams decoded) and finds none of the secrets. The page warns that a
   digital signature (a dictionary with a `ByteRange`) does not survive either, and that metadata
   inside pictures (EXIF) is not touched. XMP is read with the converter's XML reader (no DTD, no
   entities of its own, no DOM; 1 MiB limit, 200 properties); its namespace names are built so no
   address stands in the source (the privacy scan looks for one).
8. **Limits.** The memory guard of ADR 0013 applies (400 MiB of file). One worker per tool, since a
   job holds the whole file.
9. **Budgets.** `pdf-protect`: 28 KiB script, 528 KiB assets (the worker and glue 19 KiB, the file
   439 KiB gzip); `pdf-metadata`: 23 KiB script, 204 KiB assets (the worker with pdf-lib). The texts
   of both tools are their own message scopes (`src/i18n/tools/<id>.ts`, [ADR 0011](0011-spa-routing-and-i18n.md)
   addendum) and travel with the tool's chunk, which is why the script budgets are what they are. The shell gains only the
   name, description and keywords of the two tools (about 1 KiB gzip): its budget goes from 74 to 75 KiB, by the rule
   in `docs/PERFORMANCE.md`.

## Consequences

- Positive: passwords are real AES-256, written and read by the reference implementation, for any
  PDF qpdf can open (also AES-128 and RC4 files from older programs); the output is checked before
  it is offered; metadata edits keep the document; no cryptography of our own.
- Positive: two independent readers (pdf.js in the unit and end-to-end tests, Poppler where it is
  installed) agree with qpdf about every file the tests make; the round trip protect, unlock gives
  back the pages and the text.
- Negative: 439 KiB gzip more to download the first time a visitor opens the tool (lazy, cached by
  the service worker); a second copy of a PDF parser in the page (qpdf next to pdf-lib and pdf.js).
- Negative: the module is a third party's build of qpdf. Mitigations: npm provenance, a public
  Dockerfile with pinned commits, an exact version and a SHA-256 in the register, a check of every
  output. It is not a reproducible build of ours.
- Negative: an Emscripten glue file is bundled into a worker that has Node branches (empty stand-ins,
  a build warning per module).
- Negative: a metadata edit rewrites the XMP packet from six fields; a PDF/A file stops being PDF/A
  (the same happens with any edit of its metadata) and signatures break (the page says so).
- Not done: restrictions are advice to a viewer, not a lock (the page says so); no recovery of a lost
  password; no re-encryption of an already protected file in one step (remove, then protect); no
  per-object encryption options (AES-256 only; the legacy ciphers are read, never written).

## Alternatives considered

- **`@cantoo/pdf-lib`**: see the table. A fork whose writer leaves strings in clear text must not
  be the engine of a privacy tool.
- **Own AES-256 writer on pdf-lib and WebCrypto**: see the table; it also cannot remove a password,
  and a half of the feature would still need qpdf.
- **qpdf for the metadata too**: its JSON update path edits objects by number and cannot create an
  XMP packet; pdf-lib keeps the page tools' library for the one place it is enough.
- **Another WASM build** (`@jspawn/qpdf-wasm` 0.0.2, 2022; `qpdf-wasm` 0.1.0; `qpdf.js` 2.0.0, 2024):
  older qpdf versions and no provenance; `@neslinesli93/qpdf-wasm` is the one that is current and
  built in the open.
- **Indeterminate loading text instead of a progress bar**: the acceptance criterion asks for
  progress; the download is measured against the known size.
- **Encrypting only when the file is plain, and re-encrypting a protected file in one step**: more
  states and a password prompt in the "add" form; two steps are clearer.

## Open points

- qpdf and its glue are updated by hand (Dependabot opens the PR; the two pinning tests fail until
  the size, the version string and the register row are updated on purpose).
- A Content-Security-Policy for the app (ADR 0013, open point) will need `wasm-unsafe-eval` and
  `worker-src blob:` for this tool.
- The file ID is removed by the strip option only; the password tool keeps it (qpdf needs one).

## Links

- [SPEC 7](../SPEC.md#7-toolbox), [14](../SPEC.md#14-quality-ci-and-testing)
- Issue [#17](https://github.com/Mozra-the-great/stuffcloud/issues/17) (T-12)
- [ADR 0004](0004-client-side-tools.md), [ADR 0012](0012-tool-registry-and-worker-pool.md),
  [ADR 0013](0013-pdf-tools.md)
- [`docs/THIRD-PARTY-ASSETS.md`](../THIRD-PARTY-ASSETS.md) (the qpdf row)

## Addendum 2026-12-08: removing a password also removes the restrictions

Decided by the operator (question SF33, answer b) while PR [#255](https://github.com/Mozra-the-great/stuffcloud/pull/255)
was in review. Decision 6 above stays as it was written; this addendum replaces its rule about
restrictions.

- **What changes.** Removing the protection lifts the restrictions (printing, copying, editing, ...) together
  with the encryption in every case where the file can be opened: with the open password, with the owner
  password, and with no password at all when the file opens without one (a file that only has restrictions).
  The `owner-required` issue and its two messages are gone; `unlockPdf` no longer reads the encryption report
  of the input, it opens the file the way a viewer does (probe without a password, then the typed password in
  its three spellings) and writes it with `--decrypt`.
- **Why.** The restrictions are advice to a viewer, not a lock (the page says so, and now says that anyone who
  can open the file can remove them, for example with this tool): qpdf, and most "unlock PDF" pages, do
  exactly this, so a rule that only the owner password lifts them protected nothing and surprised visitors
  who own the file and hold its open password. The opinion that decision 6 recorded ("not what a password
  tool should do quietly") is answered by saying it aloud: the result text names the restrictions ("The
  password and the restrictions are removed"), and a file that opens freely says "You can remove them
  without typing anything".
- **A file that opens without a password** shows no password field in the remove form, only that sentence; a
  password typed for such a file in an older form would not be looked at (the engine ignores it, a test pins
  that). A file that asks for a password still refuses the empty text and any wrong one with the "does not
  open" message.
- **Unchanged.** The output is still checked (it must not be encrypted any more, else `unverified`), AES-128,
  RC4 and AES-256 inputs all work, and adding restrictions still needs an owner password.
- **Tests.** Both sides of every boundary: open password, owner password, no password, a typed text for a
  file that opens freely, empty and wrong text for a file that asks, restrictions of every degree (print low
  and none), legacy RC4 and AES-128 files, the arguments qpdf gets (a password file only when a password
  opened the file, no report requested), qpdf failing to write or leaving the copy encrypted, the form in
  both languages' flow (component tests) and the end-to-end spec in Chromium and Firefox with pdf.js reading
  the result.

## Addendum 2026-12-23: the Content-Security-Policy this tool needs

The open point above says that the password tool will need `worker-src blob:`. Measurement shows otherwise
([#378](https://github.com/Mozra-the-great/stuffcloud/issues/378)): the end-to-end spec `pdf-protect` passes in Chromium
with `worker-src 'self'`, and fails without `connect-src blob:`.

- **Why.** The worker is a file of the build. The WebAssembly of qpdf is what goes behind a `blob:` address
  (`src/tools/pdf-protect/load.ts`), and the worker fetches it from there; a fetch is governed by `connect-src`.
- **What the tool needs:** `script-src 'self' 'wasm-unsafe-eval'`, `worker-src 'self'`, `connect-src 'self' blob:`. A `blob:`
  address is local to the browser, so "nothing leaves the browser" still holds.
- **Not measured:** Firefox. The header set of the whole app is decided in H-01
  ([#45](https://github.com/Mozra-the-great/stuffcloud/issues/45)) and proven by the end-to-end suite in both browsers when
  it is switched on ([#47](https://github.com/Mozra-the-great/stuffcloud/issues/47)).
