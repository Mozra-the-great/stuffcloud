# Performance budgets and Lighthouse

stuffcloud has to stay fast and light (SPEC 1, 2, 7): the toolbox runs in the visitor's browser, so what
the visitor downloads is the cost. This page is the reference for the budgets, the Lighthouse gate and the
rules for changing either (T-25, [#29](https://github.com/Mozra-the-great/stuffcloud/issues/29)). Both gates
are CI jobs in the `needs` of `build`, so a PR that breaks one cannot merge.

## What is measured

Every size is **gzip at level 9**, in bytes, of the files of a production build (`vite build`, minified,
no source maps counted). That is what a visitor downloads: the Caddyfile has `encode zstd gzip`, and
brotli or zstd only make it smaller. Budgets are written in KiB (1024 bytes); a size exactly at its
budget passes, one byte more fails.

| Budget            | Where it is declared                     | What it covers                                                                                                                                                                                                                                                                                                                                                             |
| ----------------- | ---------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Shell, `scriptKb` | `web/apps/web/perf-budgets.json`         | JavaScript the first page load fetches: the `<script type="module">` and the `modulepreload` links of `index.html` (the app code, Svelte, kern, the tool registry and the shell's message catalogues: the app chrome, the shared strings and the name, description and keywords of every tool, but no tool's own texts)                                                                                                                                                                                |
| Shell, `styleKb`  | `perf-budgets.json`                      | CSS the first page load fetches: the `stylesheet` links of `index.html`                                                                                                                                                                                                                                                                                                    |
| Shell, `fontsKb`  | `perf-budgets.json`                      | The font files that CSS names: the worst case, because the browser fetches only the Unicode subsets a page needs                                                                                                                                                                                                                                                           |
| Page, `scriptKb`  | `pages` in `perf-budgets.json`           | The lazy code of one page of the app that is not a tool, counted like the script of a tool; the key is the source file of the page                                                                                                                                                                                                                                                                            |
| Tool, `scriptKb`  | `budget` in `src/tools/<id>/manifest.ts` | The tool's own lazy code: its page chunk, every chunk it imports that the first page load did not fetch (the parts tools share, such as the file drop or the select, count for each tool that uses them), and their CSS                                                                                                                                                    |
| Tool, `assetsKb`  | `budget` in the manifest                 | Everything else the tool can download: Web Worker scripts and what a worker loads in turn (the pdf.js engine, the qpdf WebAssembly file of `pdf-protect`), and later models. Found by file name in the chunks above, so it is the **upper bound** of what the tool fetches (the PDF tools share one module that names the page-picture worker, so the merge tool is charged for it though it never starts it) |

`pnpm check-budgets` (in `web/`, after `pnpm perf:build`) prints every number and exits 1 with the files and
the overshoot in bytes when a budget is exceeded. The unit tests run the same check against the real build
(`tests/build-output.test.ts`), so a local `pnpm test` shows it too. The checker and its tests are
`apps/web/scripts/perf-budget.ts` and `tests/perf-budget.test.ts`.

## The numbers (2026-11-26, 28 tools, Vite 8)

Measured on the production build of `main` at the time of T-25; the budget is the measured size plus 15 %,
rounded up to a whole KiB (a budget of 0 stays 0: a tool without a worker that gets one must say so).

| Shell        | Measured (KiB gzip) | Budget (KiB) |
| ------------ | ------------------- | ------------ |
| shell script | 92.20               | 107          |
| shell style  | 8.64                | 10           |
| shell fonts  | 200.20              | 231          |

| Tool           | Script (KiB) | Budget | Assets (KiB) | Budget |
| -------------- | ------------ | ------ | ------------ | ------ |
| base64         | 28.41        | 33     | 2.20         | 3      |
| color          | 17.30        | 20     | 0.00         | 0      |
| cron           | 15.93        | 24     | 0.00         | 0      |
| diff           | 15.12        | 18     | 4.61         | 6      |
| hash           | 16.97        | 20     | 2.83         | 4      |
| json-formatter | 20.31        | 24     | 0.00         | 0      |
| json-yaml-xml  | 33.16        | 39     | 36.54        | 43     |
| jwt            | 13.38        | 16     | 0.00         | 0      |
| lorem          | 17.03        | 20     | 0.00         | 0      |
| mac            | 18.25        | 21     | 1.33         | 2      |
| markdown       | 36.92        | 43     | 15.38        | 18     |
| password       | 10.01        | 12     | 0.00         | 0      |
| pdf-merge      | 12.65        | 19     | 695.55       | 800    |
| pdf-pages      | 16.87        | 22     | 695.55       | 800    |
| pdf-split      | 19.03        | 28     | 695.55       | 800    |
| qr             | 62.92        | 73     | 0.00         | 0      |
| regex          | 12.50        | 15     | 0.94         | 2      |
| sql-formatter  | 18.05        | 21     | 0.00         | 0      |
| subnet         | 19.30        | 23     | 0.00         | 0      |
| textops        | 18.94        | 22     | 2.67         | 4      |
| timestamp      | 11.62        | 14     | 0.00         | 0      |
| unit-converter | 12.18        | 15     | 0.00         | 0      |
| url            | 11.05        | 14     | 0.00         | 0      |
| user-agent     | 10.87        | 13     | 0.00         | 0      |
| uuid           | 16.07        | 19     | 0.00         | 0      |

| Page                                                   | Measured (KiB gzip) | Budget (KiB) |
| ------------------------------------------------------ | ------------------- | ------------ |
| `/account/tokens` (`src/account/tokens/Tokens.svelte`) | 53.26               | 65           |
| `/account/data` (`src/account/data/Data.svelte`)       | 52.07               | 61           |

The page of the own API tokens (#418) is the first page with a budget of its own, set by the same rule. Most of it is shared with the
other account pages and the admin area (kern's table and form parts, the API client). A new page may get an entry in `pages`; a page
that is named there and not in the build fails the check.

Raised with the step-up through the provider (#36): `/account/tokens` from 62 to 63 KiB. The step-up is part of the page, and its offer
of the provider adds 2.3 KiB to it: the unit-test build measures 61259 B before and 63660 B after, 172 B over the old budget. The
rule for a raise (the larger build plus 140 B, rounded up to a whole KiB) gives 63.

Raised with the same change, by the same rule: `image-edit` from 41 to 42 KiB and the shell script from 77 to 78 KiB. No code of the
editor changed. The new pages share parts with it, so the build cuts the common chunks a little differently: 41795 B without them and
41892 B with them in the unit-test build, 41993 B on the Linux CI build, 9 B over the old budget. The shell measures 78777 B (two routes
and the title of the page), which leaves 71 B of the old budget, less than the 140 B that the rule keeps for the Linux CI build.

Raised with kern 0.20.0 ([ADR 0014](adr/0014-frontend-components-from-shared-design-kit.md)), by the same rule: `image-edit` from 42 to 44 KiB
and `/account/tokens` from 63 to 64 KiB. kern's `NumberInput` reads numbers in every notation of a language, says what is wrong with a
typed text and works as part of a form (kern#252, kern#260). That is 2.8 KiB for the editor, the only page with that field, and 0.2 KiB
are its texts in both languages: 41886 B before and 44866 B after in the unit-test build, 37278 and 40103 B in `pnpm perf:build`. The
tokens page grows by 125 B to 64489 B in the unit-test build, 23 B under the old budget, less than the 140 B that the rule keeps for the
Linux CI build. The shell script gets smaller: 78769 to 77552 B, 68924 to 67496 B in `pnpm perf:build` (kern#257). `color` grows by
1.4 KiB (`ColorPicker`) and stays within its 34 KiB.

Raised with the limits of one account ([ADR 0053](adr/0053-limits-of-one-account.md)), by the same rule: `/account/data` from 60 to 61 KiB.
The page itself did not change. It shares the texts and the readers of the account page, which now says how many sites the account may
have: 57084 B before and 57647 B after in `pnpm perf:build`. The unit-test build on the Linux CI measures 61484 B, 44 B over the old
budget; with the 140 B of the rule that gives 61.

Raised with the language of the number fields (#474), by the same rule: `image-edit` from 44 to 45 KiB. The editor names the language of
the page for kern's `NumberInput`: 44913 B before and 44926 B after in the unit-test build, 40132 and 40167 B in `pnpm perf:build`. That
leaves 130 B of the old budget, less than the 140 B that the rule keeps for the Linux CI build. The shell script stays level (77544 and
77539 B).

Raised with the reasons for missing files in the copy of an account ([ADR 0058](adr/0058-the-copy-of-an-account-has-the-files-of-its-sites.md)), by
the same rule: `/account/data` from 61 to 62 KiB. The page says for each of six reasons whether waiting or the operator helps, in both languages: 62446 B before and
63117 B after in the unit-test build on Linux, 653 B over the old budget, and 59272 B after in `pnpm perf:build`. With the 140 B of the rule that gives 61.8, rounded up to 62.

Raised with the pages of the storage used ([ADR 0062](adr/0062-usage-of-the-accounts.md)), by the same rule: `/account/tokens` from 64 to 65 KiB.
The page itself did not change. It shares parts with the new pages, so the build cuts the common chunks a little differently: the unit-test
build on the Linux CI measures 65647 B, 111 B over the old budget. With the 140 B of the rule that gives 64.2, rounded up to 65.

Raised with the deletion that needs hosting ([ADR 0045](adr/0045-export-and-deletion-of-an-account.md), addendum), by the same rule: `/account/data` from 62 to 63 KiB. The page says in
both languages why an account with files cannot be deleted while hosting is off, and what helps. The unit-test build on the Linux CI measures 63498 B, 10 B over the old budget. With the 140 B of the
rule that gives 62.2, rounded up to 63.

Before T-25 the manifests carried budgets in minified, uncompressed KiB that nobody checked (for example
`qr` 160, `json-yaml-xml` 150, 50 for most tools); the gzip numbers above replace them. Most tools were
far below their old budget, so the new ones are tight on purpose.

Raised since (reviewed; the rule was approved by the operator on 2026-11-26, stuffcloud SF20): `url` to 14 KiB
(kern 0.14.0, #194), `pdf-pages` to 22 KiB and `pdf-split` to 24 KiB (kern 0.14.0 and its `SortableList` and
`SelectGrid`, #195), and `pdf-merge` to 19 KiB: the approved 16 KiB fell 65 B short once #194 was merged (16.06 KiB
measured in CI), so the rule was applied to that measurement. The unit test builds with `NODE_ENV=test` and is a few
hundred bytes to 2 KiB larger than `pnpm perf:build`; the budget has to hold for both, so a new budget is decided from
the larger of the two.

Raised again with the npm minor/patch group of #168 (svelte 5.58.0 and the other seven bumps): `pdf-split` to 28 KiB. The
bumps add about 260 B to the tool, which had 370 B of room, and CI measured 24608 B (24.03 KiB, 32 B over the 24 KiB budget);
the rule applied to that measurement gives 27.65 KiB, rounded up to 28. No cheap size reduction exists: the tool's own page
chunk is 4.5 KiB gzip and the rest is the shared parts every PDF tool is charged for (the session, `FileDrop`, `Select`,
`Sticker`, `ToolFrame`, the worker pool), which are needed by the page.

Raised again with kern's `Combobox` for the cron tool's time zone list (#202): `cron` to 24 KiB. The combobox (its own
chunk, the list popup and the anchoring code) adds 2.5 KiB to the tool: 16.00 to 18.50 KiB in `pnpm perf:build`, 20.35 KiB
in the unit-test build; the rule applied to the larger number (plus the 140 B a Linux CI build adds) gives 23.6 KiB,
rounded up to 24. The list of about 420 names is searchable by typing now, which the native `Select` is not
(it only jumps to the first letter), and the field keeps the zone in use when the text is no zone name.

Raised again with kern's `Table` for the result tables of nine tools (#202): `color` 20 to 27, `jwt` 16 to 22, `mac` 21 to
28, `regex` 15 to 21, `subnet` 23 to 29, `timestamp` 14 to 20, `unit-converter` 15 to 21, `url` 14 to 19 and `user-agent` 13 to
19 KiB (`cron` fits in the 24 KiB it got for the combobox). `Table` (its own chunk with the scroll-region watcher, the sort
state and the stacked-card CSS) adds 2.4 to 2.9 KiB gzip to each of them in the unit-test build, which is the larger one
(0.2 to 0.8 KiB over the old budget in `pnpm perf:build`); the rule applied to the unit-test size plus the 140 B a Linux CI
build adds gives the new numbers. What the tables gain: row headers, a caption, a visually hidden header for the
copy-button column, a cell that spans the rest of the row (the MAC list) and cards on a phone, none of which a hand-made
`<table>` has without its own copy of that code. The chunk is shared between the tools, so a visitor who uses two of them
downloads it once.

Raised once more with kern's `ColorPicker` for the colour tool (#202): `color` from 27 to 34 KiB. The picker (swatch button,
panel with the saturation and brightness area, the hue slider, the colour maths and the popup anchoring) adds 3.2 KiB gzip
in the unit-test build (29.26 KiB in total there, 25.96 KiB in `pnpm perf:build`); the rule applied to the larger number
plus 140 B gives 33.8 KiB, rounded up to 34. The native `<input type="color">` it replaces costs nothing in the page but is
a different dialog in every browser, cannot be named in the catalogue language and cannot be tested the same way twice.

Raised with the npm minor/patch group of #222 and #225 (svelte 5.59.2, marked 18.3.0, dompurify 3.5.0 and six more): the shell script from 107 to 112 KiB. Svelte's runtime, which sits in the shell's `kern-art` chunk, grows by about 4.5 KiB gzip (73.2 to 77.8 KiB; `pnpm perf:build` shell 97.4 to 101.5 KiB, the unit-test build 109.5 to 111.1 KiB, 111.2 KiB on the Linux CI build), and the old 107 KiB budget failed the unit test by 4.2 KiB. The new budget is the CI measurement rounded up to a whole KiB, tighter than the measured-plus-15-% rule would give (128 KiB), so the next runtime growth is seen again. Nothing in the app's own code changed; the other eight bumps do not move the shell. The growth comes with Svelte's minor release and cannot be reduced from here.

Not raised for the season layer (#199, SPEC 12): the shell script grows by 2265 B gzip (101881 to 104146 B in
`pnpm perf:build`, 99.49 to 101.71 KiB), which stays within 112 KiB, the unit-test and CI builds included. The growth is the
app's own wiring only (the shell's `Header`, `Shell` and `App` and the loader `season.ts`); kern's season code was already in
the shell through `Mascot`. Everything else loads after the first page as its own chunk: `season-layer` with kern's
`SeasonDecor`, `ThemeToggle` (with `Popover` and `Switch`), the German season names and theme texts, the generated API client
and the art URLs, 12.5 KiB JavaScript and 2.1 KiB CSS gzip; the 52 season SVGs (11.0 KiB gzip together) are emitted as files,
and a page loads only the few of the active set. The service worker caches the chunk when it loads (runtime cache), it is not
in the precache. No tool budget moves.

Not raised for kern 0.17.0 (SC-D7, `ThemeToggle` with `themeControl={false}` and `size="sm"`): `pnpm perf:build` measures the shell
script at 107577 B before and 107564 B after (105.06 to 105.04 KiB, budget 115 KiB) and no tool budget is touched; all 57 budgets
of `pnpm check-budgets` are met. The lazy `season-layer` chunk grows from 12.96 to 13.15 KiB JavaScript and from 2.10 to 2.24 KiB
CSS gzip (the new wrapper, the size variants and the new text), loaded after the first page like before.

Not raised for kern 0.17.1 (SC-K1, only the Pop and Line themes change): the shell script measures 107557 B (105.04 KiB, budget 115 KiB) and the built app differs from 0.17.0 by one byte in the `mount-app` chunk (330269 B to 330270 B, e2e build); all 57 budgets of `pnpm check-budgets` are met.

Raised with the account pages of #141 ([ADR 0028](adr/0028-session-in-the-browser.md)): 15 tool budgets by 1 KiB each, the shell not. The
account pages are lazy chunks of their own (Login, Account, the session store and the API client), so no tool downloads them. They
use two small pieces that only tool pages used before, kern's `StatusMessage` and its toast store. The bundler had merged each into a
chunk that all its users share (`ToolFrame`, `CopyButton`); with a user outside the tools each becomes a chunk of its own, and every tool
page pays 400 to 650 B gzip in the unit-test build for the extra files. The rule is the one above (the larger build, the unit-test
build, plus 140 B, rounded up to a whole KiB):

| Part                     | Unit-test build before | after   | Production build after | Budget before | Budget after |
| ------------------------ | ---------------------- | ------- | ---------------------- | ------------- | ------------ |
| shell, script            | 75999 B                | 76491 B | 67114 B (65.54 KiB)    | 75            | 75           |
| base64, script           | 35105 B                | 35714 B | 31539 B (30.80 KiB)    | 35            | 36           |
| diff, script             | 20047 B                | 20487 B | 17504 B (17.09 KiB)    | 20            | 21           |
| hash, script             | 22308 B                | 22869 B | 19772 B (19.31 KiB)    | 22            | 23           |
| image-background, script | 23240 B                | 23705 B | 21243 B (20.75 KiB)    | 23            | 24           |
| image-pixelate, script   | 26109 B                | 26533 B | 23642 B (23.09 KiB)    | 26            | 27           |
| jwt, script              | 23119 B                | 23685 B | 20585 B (20.10 KiB)    | 23            | 24           |
| mac, script              | 28040 B                | 28685 B | 25415 B (24.82 KiB)    | 28            | 29           |
| password, script         | 13991 B                | 14558 B | 12495 B (12.20 KiB)    | 14            | 15           |
| pdf-merge, script        | 21307 B                | 21708 B | 19265 B (18.81 KiB)    | 21            | 22           |
| pdf-metadata, script     | 23141 B                | 23539 B | 20868 B (20.38 KiB)    | 23            | 24           |
| pdf-protect, script      | 28126 B                | 28533 B | 25189 B (24.60 KiB)    | 28            | 29           |
| pdf-split, script        | 29295 B                | 29771 B | 26548 B (25.93 KiB)    | 29            | 30           |
| textops, script          | 25268 B                | 25829 B | 22351 B (21.83 KiB)    | 25            | 26           |
| unit-converter, script   | 20975 B                | 21568 B | 18781 B (18.34 KiB)    | 21            | 22           |
| uuid, script             | 20870 B                | 21439 B | 18301 B (17.87 KiB)    | 21            | 22           |

Tried and rejected: keeping the pieces together with `output.codeSplitting.groups` in `vite.config.ts`. Any group makes the shell script
grow by 4 to 7.4 KiB gzip (production, 67114 B to between 71146 and 74545 B), which every visitor pays on the first page. The shell itself
grows by 492 B (the header entry in two languages, two routes and the check of the login target) and has about 0.2 KiB left under the rule. `image-edit`
needs no raise of its own: the 41 KiB of the #279 follow-ups cover it (41367 B in the unit-test build with both changes).

Raised with the registration and password pages of #141 ([ADR 0030](adr/0030-link-secrets-and-password-pages.md)): the shell script from 75
to 76 KiB, no tool. The unit-test build measures 76463 B before and 76820 B after, 20 B over the old budget; the production build
67100 B before and 67466 B (65.88 KiB) after. The 0.35 KiB are the three routes, their paths and the names of the chunks and
styles they load; the pages, their forms and all their texts are lazy chunks. The rule is the one above (76820 B plus 140 B, rounded up to a whole KiB).

Raised with the tools an admin can switch off (#39, [ADR 0038](adr/0038-tool-switches.md)): the shell script from 76 to 77 KiB, no tool. The
unit-test build measures 77666 B before and 78069 B after, 245 B over the old budget; the production build 68628 B (67.02 KiB) after. The
0.4 KiB are what has to be there before the first drawing: the last known answer, the list without the switched-off tools, and routes that can
be unavailable. Asking the server and remembering the answer are a lazy chunk. The rule is the one above (78069 B plus 140 B, rounded up to a whole KiB).

Raised for the picture kinds of #294 ([ADR 0022](adr/0022-pdf-compress.md), addendum): the assets of `pdf-compress` from 179 to 251 KiB. The
tool reads JPEG 2000 now, which no browser but Safari does, with `openjpeg.wasm` of the installed `pdfjs-dist` (220817 B, 70345 B gzip); the rest is
about 3 KiB of worker code (the readers for JPEG 2000 headers, indexed and CMYK pictures). `pnpm perf:build` measures 256401 B (250.39 KiB); plus the
140 B a Linux CI build adds and rounded up to a whole KiB that is 251. The file is requested when a document has a picture of that kind and never
otherwise, so for most visitors the download grows by the 3 KiB only. The script stays within its 22 KiB (19735 B, 19.27 KiB); shell and other tools do not move.

Raised for the colour profiles of #345 ([ADR 0022](adr/0022-pdf-compress.md), addendum): the assets of `pdf-compress` from 251 to 252 KiB. The
worker reads the header of a profile and of a JPEG over one (`src/images/sniff.ts`, the reader the image tools have) before it takes a picture on:
1164 B more, 257565 B (251.53 KiB) in `pnpm perf:build`; plus the 140 B a Linux CI build adds and rounded up to a whole KiB that is 252. Script: 19749 B, within its 22 KiB.

Raised for grey pictures with a colour profile, #353 ([ADR 0022](adr/0022-pdf-compress.md), addendum): the assets of `pdf-compress` from 252 to 254 KiB. The
worker has an encoder of its own for a JPEG with one component (`grey-jpeg.ts`), which no browser writes: 1483 B more, 259048 B (252.98 KiB) in `pnpm perf:build`;
plus the 140 B a Linux CI build adds that is 253.1, rounded up 254. It is too small to be worth a file of its own; MozJPEG in WebAssembly would be 70 KB. Script: 19759 B, within its 22 KiB.

Raised with the npm minor/patch group of #324 (marked 18.4.1, svelte 5.60.2 and eleven more): `markdown` from 43 to 50 KiB. The tool grows by 686 B gzip in
`pnpm perf:build` (41919 to 42605 B) while the other tools stay level or shrink by a few bytes, except `image-edit`, whose own code changed since that `main` build;
so the growth comes with `marked`, which only this tool loads. The unit-test build, the larger one, measures 44470 B (43.43 KiB) in CI, 438 B over the old budget;
the rule (plus 15 %) applied to it gives 49.94 KiB, rounded up to 50. The parser is what the tool is for and cannot be loaded later.

Changed with the npm minor/patch group of #413 (marked 18.4.2, svelte 5.61.1, vite 8.4.4 with rolldown 1.5.1 and four more): `markdown` from 50 to 32 KiB of
script and from 18 to 21 KiB of assets. marked 18.4.2 fixes about twenty parser rules, and its one prebuilt file grows from 17741 to 18885 B gzip; the
worker that holds it goes from 17743 to 18692 B, 260 B over the old budget, and nothing in it can be left out or loaded later. The page chunk held a second copy
of the parser that only the tests called; without it the script falls from 44986 to 27645 B in the unit-test build (43092 to 25754 B in `pnpm perf:build`), so
the tool as a whole is 16 KiB smaller. Both budgets are the rule (plus 15 %) on the larger build. rolldown 1.5 also moves Svelte's `$state.snapshot` from the shell into the
chunk of kern's slider, which put `image-convert` 11 B over its 37 KiB; `image-convert` and `image-pixelate` no longer call it (their settings are plain derived
objects), and `image-convert` measures 37328 B (37412 B before).

Added with the two converters of T-11 (#16, [ADR 0013](adr/0013-pdf-tools.md) addendum), measured on the production build of the
branch (the unit-test build, the larger of the two, plus the 140 B a Linux CI build adds, rounded up to a whole KiB):

| Tool           | Script (KiB) | Budget | Assets (KiB) | Budget |
| -------------- | ------------ | ------ | ------------ | ------ |
| images-to-pdf  | 21.38        | 22     | 175.36       | 176    |
| pdf-to-images  | 21.50        | 22     | 844.50       | 845    |

`images-to-pdf` has its own worker (`images-worker`: pdf-lib, which the tool uses to write the file, and the image reader; 175.4 KiB
gzip) and never starts the pdf.js engine. `pdf-to-images` is charged for the whole PDF family because it opens the file with
the shared session (the ops worker, the picture worker, the pdf.js parser) and draws with its own `render-worker` (pdf.js again,
152.7 KiB): 845 KiB is the upper bound of what it downloads; a visitor who uses it after another PDF tool has the parser and the
ops worker cached already. Two budgets moved with the new tools: the shell script from 112 to 115 KiB (the new catalogue texts
in German and English sit in the shell's message catalogues: 114.21 KiB in the unit-test build, 114.35 KiB with the CI margin) and
`pdf-pages` from 23 to 24 KiB (23.32 KiB measured: the shared `names` module is imported by the new tools too, so Rollup puts it in
a chunk of its own, 403 B, which the page loads instead of carrying it inline). Neither can be made smaller from the app: the
texts are the tools' own copy, and the split is the price of sharing the module.

Added with the two PDF tools of T-12 (#17, [ADR 0018](adr/0018-pdf-password-and-metadata.md)), measured on the branch merged onto main after
the tools' own texts moved out of the shell (#264, below). The texts of both tools are their own scopes
(`src/i18n/tools/pdf-protect.ts`, `pdf-metadata.ts`, with the shared PDF texts as a base) and load with the tool's chunk; the shell
catalogue gets only `tool.<id>.name|description|keywords` of the two. The rule is the one above (the larger build, the unit-test
build, plus the 140 B a Linux CI build adds, rounded up to a whole KiB):

| Part                  | Unit-test build | Production build (`pnpm perf:build`) | Budget before | Budget after |
| --------------------- | --------------- | ------------------------------------ | ------------- | ------------ |
| shell, script         | 75875 B         | 66310 B (64.76 KiB)                  | 74            | 75           |
| pdf-protect, script   | 28191 B         | 24878 B (24.29 KiB)                  | (new)         | 28           |
| pdf-protect, assets   |                 | 458.33 KiB                           | (new)         | 528          |
| pdf-metadata, script  | 23240 B         | 20582 B (20.10 KiB)                  | (new)         | 23           |
| pdf-metadata, assets  |                 | 177.21 KiB                           | (new)         | 204          |

The shell grows by 1076 B gzip (74799 B on main before this merge, in the unit-test build) for the six texts of the two manifests; the
tools' pages hold their other texts. `pdf-protect` downloads its own worker with the Emscripten glue (19.1 KiB gzip) and the qpdf
WebAssembly file (439.1 KiB gzip), only when the tool opens (a test shows the home page requests no `.wasm`); the share of the
download is shown as a progress bar. The `assets` budget covers both. `pdf-metadata` has a worker with pdf-lib (the same engine as
`images-to-pdf`, 177.2 KiB) and never starts pdf.js or qpdf. The asset budgets are the measure plus 15 %, rounded up, as for every
new tool.

Added with the PDF compressor of T-13 (#18, [ADR 0022](adr/0022-pdf-compress.md)), by the same rule (the unit-test build, plus the 140 B a Linux CI
build adds, rounded up to a whole KiB; the asset budget is the production measure plus the same margin):

| Part                  | Unit-test build | Production build (`pnpm perf:build`) | Budget before | Budget after |
| --------------------- | --------------- | ------------------------------------ | ------------- | ------------ |
| pdf-compress, script  | 21688 B         | 19348 B (18.89 KiB)                  | (new)         | 22           |
| pdf-compress, assets  |                 | 182612 B (178.33 KiB)                | (new)         | 179          |

The tool has one worker with pdf-lib (the same engine as `pdf-metadata`) plus the picture engine of the tool (content-stream scan,
resampling, the browser's own JPEG encoder through `OffscreenCanvas`); it never starts pdf.js or qpdf (the spike measured qpdf at under
one point of extra reduction for 440 KiB, ADR 0022). No picture codec is shipped: the browser's is used, so the download is the worker
only. The shell budget is untouched (the three manifest texts of the tool are the only addition to it, and the unit test
`stays within every performance budget` is green with 75 KiB); the tool's own texts load with its chunk
(`src/i18n/tools/pdf-compress.ts`).

Lowered and raised with the tools' own texts moving out of the shell (#264, [ADR 0011](adr/0011-spa-routing-and-i18n.md) addendum).
**Cause.** The performance median of the Lighthouse gate on PR #255 (two PDF tools) was 94 (runs 94, 94, 94, 96, 94) against 96 on
`main` (96, 96, 95, 96, 96). The `lighthouse-reports` artifact was empty in every run: the directory is `.lighthouse` and
`upload-artifact` skips hidden files, so the job now sets `include-hidden-files: true` and the reports are there from the next
run on. The build logs of both runs show the cause: the `mount-app` chunk, the one script of the first load, grows from 108.28 to
113.09 kB gzip (327.23 to 344.54 kB raw, Vite's kB are 1000 bytes), and the only shell code that #255 changes is the two message catalogues (+269
lines) and two manifests, because every tool kept all its texts, in German and English, in `src/i18n/messages/`. On the
development machine (the CI numbers differ, the direction does not; five runs, median) the same shell before and after this change
reads: performance 93 to 96, first contentful paint 1918 to 1779 ms, largest contentful paint 2899 to 2680 ms, total blocking time
63 to 60 ms, 195888 to 152752 bytes transferred. So it is bytes and parse time of the script the first paint waits for (FCP and LCP
under the mobile profile's 4x CPU slowdown), not blocking time: each tool's strings cost every visitor of the shell, and each
new tool added to it.

**Shell** (`pnpm perf:build`; the unit-test build is the larger one): the script measures 107559 B (105.04 KiB) before and
64438 B (62.93 KiB) after, 116956 B (114.21 KiB) and 73629 B (71.90 KiB) in the unit-test build. The budget follows reality
(the larger of the two builds plus the 140 B a Linux CI build adds, rounded up to a whole KiB: 73629 + 140 B = 72.04 KiB):
`scriptKb` **115 to 73**. Style (8865 B) and fonts do not change.

**Tools.** A tool's chunk now holds its texts in both languages (the files of a tool read them with the `t` of
`src/i18n/tools/<id>.ts`, the five PDF tools also with the shared `src/i18n/shared/pdf.ts`). In the unit-test build the tool scripts
grow by 0.33 to 5.11 KiB gzip, 54.2 KiB over all 27 tools against the 42.3 KiB the shell loses: the 11.9 KiB more in total come
from gzip finding less to share in 27 small files than in one large one, and from the shared PDF texts, which sit in one chunk
that each of the five PDF tools is charged for (a visitor downloads it once). Every budget is the rule applied to the larger of
the two builds plus 140 B, and only the ones that no longer fit are raised, **20 of 27**:

| Tool           | Script before (unit-test build, KiB) | after (KiB) | Budget before | Budget after |
| -------------- | ------------------------------------ | ----------- | ------------- | ------------ |
| base64         | 32.85                                | 34.30       | 34            | 35           |
| cron           | 24.04                                | 26.08       | 25            | 27           |
| diff           | 18.82                                | 19.64       | 19            | 20           |
| hash           | 20.66                                | 21.80       | 21            | 22           |
| images-to-pdf  | 21.38                                | 25.19       | 22            | 26           |
| json-formatter | 24.01                                | 26.16       | 25            | 27           |
| json-yaml-xml  | 36.85                                | 41.95       | 39            | 43           |
| jwt            | 19.96                                | 22.56       | 22            | 23           |
| lorem          | 20.57                                | 20.89       | 21            | 22           |
| password       | 12.82                                | 13.65       | 13            | 14           |
| pdf-merge      | 18.22                                | 20.83       | 19            | 21           |
| pdf-pages      | 23.30                                | 26.19       | 24            | 27           |
| pdf-split      | 26.05                                | 28.54       | 28            | 29           |
| pdf-to-images  | 21.46                                | 24.75       | 22            | 25           |
| regex          | 18.58                                | 21.24       | 21            | 22           |
| sql-formatter  | 21.10                                | 21.91       | 22            | 23           |
| subnet         | 25.59                                | 29.12       | 29            | 30           |
| textops        | 22.82                                | 24.65       | 23            | 25           |
| url            | 17.41                                | 18.95       | 19            | 20           |
| uuid           | 19.62                                | 20.37       | 20            | 21           |

The other seven tools (`color`, `mac`, `markdown`, `qr`, `timestamp`, `unit-converter`, `user-agent`) stay within their budgets
with the 140 B margin and are not touched; the asset budgets do not move. A visitor who opens a tool downloads its texts with it, as
before for the shell, and a visitor who opens none no longer downloads any: the first page load is 42.1 KiB gzip lighter.
The offline precache below is measured again on this build.

Added with the image editor of T-14 (#19, [ADR 0019](adr/0019-image-editing.md)) and kern 0.18.0 (`SelectionFrame`, kern#233). The tool's
texts are its own scope (`src/i18n/tools/image-edit.ts`, with the shared PDF texts as a base), so they travel with its chunk.
The rule is the one above (the larger build plus 140 B, rounded up to a whole KiB):

| Part                | Unit-test build | Production build (`pnpm perf:build`) | Budget before | Budget after |
| ------------------- | --------------- | ------------------------------------ | ------------- | ------------ |
| image-edit, script  | 37.52 KiB       | 33.53 KiB                            | (new)         | 38           |
| image-edit, assets  |                 | 5.11 KiB                             | (new)         | 6            |
| shell, script       | 74799 B         | 65272 B (63.74 KiB)                  | 73            | 74           |
| pdf-to-images, script | 25630 B       | 22.64 KiB                            | 25            | 26           |

The script of the tool is the page (the fields, the results, both languages' texts: about 3.7 KiB gzip), kern's file drop, select,
checkbox, `SelectionFrame` and the shared ZIP writer, which every tool that uses them is charged for. The assets are the tool's
worker (`worker.ts`: the decoder and encoder seam, the turn/crop pass and the resize, 5.1 KiB gzip; kern's geometry functions it
imports add 0.1 KiB), which loads when the first picture is added; because it imports from kern's index file, the worker build runs
the Svelte plugin too (`worker.plugins` in `vite.config.ts`, ADR 0014 addendum) and the bundler drops every component the worker
does not use. No dependency was added. The shell grows by 834 B (64438 to 65272 B) in the production build: the `selectionFrame`
texts that kern 0.18.0 adds to its catalogue, the three catalogue keys and the manifest of the tool; the shell budget follows the
rule, 73 to 74. `pdf-to-images` is 30 B over its budget in the unit-test build after kern 0.18.0 and the move of the format list to
`src/images/`, 25 to 26.

**Measured with a large picture** (`pnpm e2e:build && node perf/image-large.ts`, Chromium 159 on a Windows 11 laptop, a noisy
PNG of 5472 x 3648 px = 20.0 MP, 26.4 MB; click on "Apply changes" until the download is offered):

| Job                                            | Time    | Worst frame on the page | Longest task on the page |
| ---------------------------------------------- | ------- | ----------------------- | ------------------------ |
| Read the file and draw the preview             | 0.9 s   |                         |                          |
| Resize to 2736 px wide (area average, PNG)     | 1.9 s   | 20 ms                   | 67 ms                    |
| Resize to 4000 px wide, JPEG quality 90        | 2.4 s   | 20 ms                   | 95 ms                    |
| Turn a quarter and crop to 16:9, PNG           | 1.4 s   | 23 ms                   | 98 ms                    |
| Enlarge to 150 % (8208 x 5472 = 44.9 MP, PNG)  | 21.4 s  | 19 ms                   | 94 ms                    |

The page stays responsive in every job (the work is in the worker). The acceptance target of the issue (a 20 MP resize under 3 s)
is met for shrinking and for the transform pass; enlarging by half to 45 MP, the largest result the limit allows, is slow
because every output pixel takes a four-by-four neighbourhood in plain JavaScript and the PNG encoder then writes 45 MP.

**Memory of two large edits** (issue #279; `pnpm e2e:build && node perf/image-memory.ts [--width 5000 --height 5000]`, one to two minutes, Chromium 160
on the same Windows 11 laptop, 2026-12-22). One or two JPEG pictures of 7071 x 7071 px = 50.0 MP (13.6 MB each) are added, "Rotate right" and "Save as PNG" are
set, "Apply changes" is clicked, and the resident memory of every browser process (page, workers, GPU, network, browser; summed) is read from the
operating system about every 100 ms until the downloads are offered. The baseline is taken with the pictures loaded and the preview drawn, before
the click; "edit" is the highest sum minus that baseline. Every run is in a fresh browser; the table gives the range of three runs (of six for one 50 MP picture).
The method counts what the operating system counts as resident (shared pages included) and can miss a spike shorter than its sampling. The numbers
are for comparing two ways of doing the same work; a phone was not measured.

| Work                                            | Edit memory (MiB) | Time         | Highest browser total (MiB) |
| ----------------------------------------------- | ----------------- | ------------ | --------------------------- |
| One 50 MP picture                               | 441 to 491        | 4.4 to 4.9 s | 1082                        |
| Two 50 MP pictures, both at once (before)       | 1085 to 1125      | 4.9 to 5.4 s | 1719                        |
| Two 50 MP pictures, one after the other (after) | 552 to 778        | 8.9 to 9.4 s | 1371                        |
| One 25 MP picture                               | 221 to 281        | 2.4 s        | 756                         |
| Two 25 MP pictures, both at once (after)        | 428 to 547        | 2.9 s        | 1058                        |

An edit needs about 9 to 10 bytes a pixel on top of the baseline (the decoded picture, the turned copy and the encoder's copy). Two of the largest pictures
at the same time took 1.1 GiB, more than twice as much as one, and a tab that goes over its limit is killed without an error the tool could put into a
sentence. So the editor limits what it works on at once by pixels, not by jobs (`src/tools/image-edit/gate.ts`): 50 megapixels, the weight of an edit
the larger of the picture and the result, of a preview the picture; reading a header holds no pixels and is not limited. Two pictures of 25 MP
still run side by side; two of 50 MP go one after the other, which takes 350 MiB off the highest total and costs time (about 9 s instead of 5 s).
The second edit does not come down to the memory of one, because something of the first stays behind (its finished PNG waits to be
saved, and the browser frees the rest when it likes); this was not traced further.

The follow-ups of #279 grow the script of `image-edit`: the texts of the touch choice and of the new status (German and English), the code that
says them and follows the pointer, the gate, and the place kept for the preview. The unit-test build is 40896 B gzip
(40896 + 140 B = 40.07 KiB), the production build 36560 B (35.70 KiB); by the rule the budget goes from 39 to 41 KiB. The assets (the worker, 5.16 KiB),
the shell and the other tools do not change.

Added with the image converter of T-15 (#20, [ADR 0021](adr/0021-image-convert-compress.md)). The tool's texts are its own scope
(`src/i18n/tools/image-convert.ts`), so they travel with its chunk; the shell only gains the name, description and keywords. The rule is
the one above (the larger build plus 140 B, rounded up to a whole KiB):

| Part                  | Unit-test build | Production build (`pnpm perf:build`) | Budget before | Budget after                           |
| --------------------- | --------------- | ------------------------------------ | ------------- | -------------------------------------- |
| image-convert, script | 34839 B         | 31025 B (30.30 KiB)                  | (new)         | 35                                     |
| image-convert, assets |                 | 1216605 B (1188.09 KiB)              | (new)         | 1189                                   |
| shell, script         | 74812 B         | 65535 B (64.00 KiB)                  | 75            | 75 (the unit-test build grows by 13 B) |

The assets of the tool are its worker (the decoder and encoder seam, the comparison, the format filters and the two readers of
headers), two WebAssembly files and their glue, each in a lazy chunk of the worker:

| Part (gzip level 9)                                              | Size                 | When it is fetched                                              |
| ---------------------------------------------------------------- | -------------------- | --------------------------------------------------------------- |
| worker (`worker.ts` with the filters and the AVIF header reader) | about 22 KiB         | when the first picture is added                                 |
| `avif_enc.wasm` (libavif with libaom, single thread)             | 1125519 B (1099 KiB) | when a picture is saved as AVIF for the first time              |
| `squoosh_oxipng_bg.wasm` (oxipng)                                | 76133 B (74 KiB)     | when a PNG is saved with "Smaller PNG files" for the first time |

A visitor who only saves JPEG, WebP or PNG without the optimiser never downloads either file. The page says what the first AVIF costs
(1.1 MiB) and what the optimiser costs (76 KiB) next to the setting. The offline service worker
([ADR 0017](adr/0017-offline-service-worker.md)) keeps same-origin assets after their first use, so both files are stored after they
were used once and the second visit needs no download; the 1.1 MiB is part of what a visitor who used AVIF stores (decoded 3.3 MiB).
`image-edit` grows from 5.11 to 5.16 KiB of assets because the two image tools now share a chunk of the decoder seam in a different way
(its budgets stay 39 and 6 KiB); `pdf-to-images` and `images-to-pdf` stay within theirs. No budget was raised beyond the rule.

**Measured with the real codecs** (Node 24, the files of the installed packages, one thread; the worker in the browser runs the same
code at about the same speed): 25 MP is the limit of both (`MAX_AVIF_PIXELS`, `MAX_OPTIMISE_PIXELS`): saving 25 MP as AVIF took
about 10 s and 0.7 GB of memory, optimising 25 MP of PNG about 11 s and 1.4 GB, which is why the tool refuses larger pictures for
these two with a sentence (the other formats go up to the 50 MP of the image editor). A 640 x 480 test picture (the set of ADR 0021)
took 46 to 285 ms through oxipng.

Raised with the choice to keep author and copyright notice (#285, [ADR 0029](adr/0029-keep-author-and-copyright.md)), by the same rule (the
larger build plus 140 B, rounded up to a whole KiB):

| Part                  | Unit-test build | Production build (`pnpm perf:build`) | Budget before | Budget after |
| --------------------- | --------------- | ------------------------------------ | ------------- | ------------ |
| image-convert, script | 37540 B         | 33476 B (32.69 KiB)                  | 35            | 37           |
| image-convert, assets | 1221838 B       | 1221838 B (1193.20 KiB)              | 1189          | 1194         |

The script grows by the two checkboxes, their texts and the sentences about what was kept in both languages, the place kept for the comparison and the
press gate. The assets grow by about 5 KiB in the worker: the readers for EXIF, XMP, IPTC and PNG text, the XML reader of the JSON, YAML and XML
converter that the XMP reader uses, and the writers for four formats. No dependency and no file to download was added.

Added with the background remover and the pixel-art filter of T-16 (#21, [ADR 0024](adr/0024-background-removal-and-pixel-art.md)). Each tool's
texts are its own scope (`src/i18n/tools/image-background.ts`, `image-pixelate.ts`), so they travel with its chunk; the shell only gains the names,
descriptions and keywords (production shell script 65.12 KiB, budget 75 KiB, unchanged). The rule is the one above (the larger of the two builds plus
140 B, rounded up to a whole KiB; the asset budget is the production measure plus the same margin):

| Part                      | Unit-test build | Production build (`pnpm perf:build`) | Budget before | Budget after |
| ------------------------- | --------------- | ------------------------------------ | ------------- | ------------ |
| image-background, script  | 23231 B         | 20883 B (20.39 KiB)                  | (new)         | 23           |
| image-background, assets  | 8092927 B       | 8092927 B (7903.25 KiB)              | (new)         | 7904         |
| image-pixelate, script    | 26090 B         | 23279 B (22.73 KiB)                  | (new)         | 26           |
| image-pixelate, assets    | 6622 B          | 6622 B (6.47 KiB)                    | (new)         | 7            |

**The model counts as an asset** (the rule above: "models" are found by file name in the chunks of the tool, so the figure is the upper
bound of what the tool fetches). The assets of `image-background` are its worker (the cut, the matte and the segmenter, with the JavaScript of the `onnxruntime-web` `wasm`
build), the runtime's WebAssembly file and the model:

| Part (gzip level 9)                               | Size                  | When it is fetched                                              |
| ------------------------------------------------- | --------------------- | --------------------------------------------------------------- |
| worker with the `onnxruntime-web` glue            | 55708 B (54 KiB)      | when the first picture is added                                 |
| `ort-wasm-simd-threaded.wasm` (ONNX Runtime, one thread) | 3799585 B (3711 KiB) | when the first picture is cut                              |
| `u2netp.onnx` (U²-Netp)                           | 4237634 B (4138 KiB)  | when the first picture is cut                                   |

A visitor who only reads pictures and never cuts one downloads the worker and nothing else. The page says what the first cut costs
(`DOWNLOAD_GZIP_BYTES`, 8.1 MB, which a unit test holds between the gzip size of both files and 5 % above it) and, after it, that the model is in the
browser. The offline service worker ([ADR 0017](adr/0017-offline-service-worker.md)) keeps same-origin assets after their first use, so both
files are stored once and the second visit needs no download, and no network at all (`image-background-offline.spec.ts` stops the server and
cuts again); the 19.4 MB the browser stores is decoded size, 7.7 MiB gzip on the wire. `image-pixelate` has a worker of its own (the grid,
the palette, the dithering, the PNG writer: 6.5 KiB gzip) and no file to download. No budget was raised beyond the rule.

**Measured in Chromium 159** (Playwright, the production build on `localhost`): one cut of a 512 x 384 picture takes 2.4 s the first time (with the
19.4 MB read from the server) and 1.9 s after that, from the click to the result; in Node the same model takes 1.4 s a picture and the process
reaches 327 MiB.

## Changing a budget

A budget goes up only in a reviewed change: the `budget` of the tool manifest, or `perf-budgets.json` for the
shell, with the reason (the library, the feature, the measured numbers) in the PR description. Prefer making
the code smaller or loading it later: a large dependency belongs in a lazy chunk or a worker, not in the
shell. A new tool starts from `pnpm new-tool`, runs `pnpm perf:build && pnpm check-budgets`, and sets its
`budget` to the measured size plus 15 % in the same PR. Dependabot bumps that grow a tool past its budget
fail the job the same way, and are decided the same way. A tool's own texts are part of its budget: they live in
`src/i18n/tools/<id>.ts` and load with the tool; a text added to the shell catalogues (`src/i18n/messages/`) instead is
downloaded by every visitor of the first page and shows in the Lighthouse score, so only what the shell itself renders
belongs there (#264).

## Lighthouse

Job `lighthouse` audits the shell (`/`) of the production build with Lighthouse
(`pnpm perf:build && pnpm lighthouse`, Chromium locally through `CHROME_PATH`; the minimums are in
`perf-budgets.json`):

| Category       | Minimum (median of 5 runs) |
| -------------- | -------------------------- |
| Performance    | 95                         |
| Accessibility  | 95                         |
| Best practices | 95                         |

Deterministic by construction:

- **Production build, never the dev server.** `scripts/static-server.ts` serves `dist-perf/` the way the
  Caddyfile serves the app: gzip for text, hashed assets cached for good, index fallback, `no-cache` for the
  rest. `vite preview` sends no compression, which would make Lighthouse's simulated slow 4G measure bytes a
  visitor never downloads. The page is addressed as `localhost`, which browsers treat as a secure origin (a real
  instance has HTTPS).
- **Pinned tools.** Lighthouse is an exact version in `package.json` and the lockfile; CI runs it in the Chromium
  build of the Playwright version of the lockfile (the one the e2e job uses), not in whatever the runner image
  ships.
- **Fixed settings.** Lighthouse's own mobile profile (emulated phone, slow 4G, 4x CPU slowdown) with `simulate`
  throttling, which computes the result from the trace instead of sleeping through it, so the load of the machine
  moves it little. Only the three categories above run. Chrome gets a fresh profile for each run and a
  `--host-resolver-rules` that makes everything but `localhost` unreachable, so the run never depends on the
  network (or on software that injects scripts into pages).
- **A run starts on a page of the app's origin, not on `about:blank`.** The page has the header set of the app, and
  `Cross-Origin-Opener-Policy: same-origin` makes Chrome swap the renderer process on the way from `about:blank`. The new
  process sometimes starts to record too late, the trace has no start of the navigation (`NO_NAVSTART`), and the run has no
  performance score. So a run starts on a missing asset: `404`, a line of text, the same headers, nothing loaded. The page is
  measured with every header, and the scores are the same: median 98 either way in 30 runs each, of which 4 had no score from
  `about:blank` and none from the page of the origin.
- **Median of five runs per category**, never one run: a single run varies by a few points with the speed of
  the machine. If a run is flaky, the answer is more runs or fixing the cause, **never a lower minimum**; the
  numbers of every run are in the job summary and the HTML report of each run is the artifact `lighthouse-reports`.

The performance score is mostly the first load of the shell (FCP, LCP, total blocking time, layout shift), so
it is what the shell budgets above protect: more JavaScript in the first load costs score directly.

Measured at the time of T-25 (job `lighthouse` of #189, five runs, identical from run to run): performance 99,
accessibility 100, best practices 100. The same build on a development machine scored performance 96; there the
best-practices number was lower only because security software injected a script over plain HTTP, so the CI
runner is the reference.

## Offline use

The service worker `/sw.js` (T-25b, [#190](https://github.com/Mozra-the-great/stuffcloud/issues/190),
[ADR 0017](adr/0017-offline-service-worker.md)) keeps the shell and every tool a visitor has used working without a
network. It is registered after `load`, so the first page load and the Lighthouse score do not wait for it; then it
fetches the shell into a cache named after the build and takes over.

**What the precache holds** (production build of 2026-12-09, after the tools' texts left the shell, #264; the Cache API stores
the decoded files, the transfer is gzip as the server sends it):

| Part                                                              | Files | Stored (KiB) | Transfer (KiB) |
| ----------------------------------------------------------------- | ----- | ------------ | -------------- |
| Shell page `/`                                                    | 1     | 0.6          | 0.3            |
| JavaScript (entry, preloads, home, tools list, not found)        | 7     | 192.8        | 68.3           |
| CSS                                                               | 5     | 51.6         | 11.2           |
| Pictures (logo, 9 mascots, 42 tool stickers)                      | 52    | 26.8         | 12.8           |
| Fonts (all six subsets, the worst case of the shell budget)      | 6     | 200.1        | 200.1          |
| **Total**                                                         | 71    | **471.7**    | **292.7**      |

The worker script itself is 4.6 KiB (1.9 KiB gzip). Most of the precache is what the first page load fetched anyway
(the browser's HTTP cache answers it, the hashed files are `immutable`); what it adds is the pages the first load did
not open, the stickers and the font subsets the page did not need.

**What the runtime cache adds:** a tool's files when the tool is opened (its chunks, workers and their assets), so
each tool adds at most its two budgets above (`scriptKb` + `assetsKb`): 15 to 73 KiB of script for most tools, plus
up to 845 KiB of assets for a PDF tool (the pdf.js engine, shared by merge, pages, split and PDF to images: a visitor who uses
all four stores it once; images to PDF adds its own 176 KiB worker, protect and metadata do not use pdf.js: `pdf-protect` brings the
qpdf WebAssembly file, 528 KiB of assets, `pdf-metadata` its pdf-lib worker, 204 KiB). A visitor who opened every tool stores the
shell plus at most the sum of the tool budgets, the shared engine counted once (T-12 numbers, 750 KiB of script budgets plus 1835 KiB
of asset budgets, about 2.5 MiB gzip, more decoded). A new
build gets a new cache and the old one is deleted when the new worker takes over, so the storage never holds two builds
for longer than the switch.

**Budgets:** no new budget. The precache is the shell budget (the files `index.html` loads, plus the three page chunks,
the stickers and the font subsets, all of which the shell budgets or the tool budgets already count), and the runtime
cache is bounded by the tool budgets. The worker is small and loads after `load`; the Lighthouse gate measures the
shell with the worker registered, and its minimums (95) stay as they are.

**Servers:** `/sw.js` is served `Cache-Control: no-cache` (Caddy: its own block, never the index fallback;
`scripts/static-server.ts`: every non-asset file; `vite preview`: every file), and the app registers it with
`updateViaCache: 'none'`, so a new deployment reaches every visitor on the next page load.
