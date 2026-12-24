# ADR 0014: Frontend components from the shared design kit kern

- Status: Partly superseded by ADR 0016 (decision 4, the design source, and the generated `tokens.css` of decision 3; the rest stays accepted)
- Date: 2026-11-26
- Decided in: issue [#121](https://github.com/Mozra-the-great/stuffcloud/issues/121) (readiness
  re-check of 2026-11-26), kern's readiness programme
  ([kern#60](https://github.com/Mozra-the-great/kern/issues/60)), [SPEC 4](../SPEC.md#4-architecture-overview),
  [SPEC 12](../SPEC.md#12-design-and-ux)
- Supersedes: nothing. The design rules of [SPEC 12](../SPEC.md#12-design-and-ux) and
  [`docs/design/README.md`](../design/README.md), the animation runtime of
  [ADR 0008](0008-pixel-art-animation-runtime.md) and the test strategy of
  [ADR 0007](0007-test-strategy.md) stay as they are; this record only changes where the base
  components come from.

## Context

`web/apps/web/src/ui` holds the base components of the first build: Button, LinkButton, Card,
Checkbox, CodeBlock, Dialog, FileDropzone, Input, Progress, Select, Tabs, TabLinks, Tile, TileGrid,
ToastRegion and the Mascot, with their CSS, helpers and tests. The same components are needed by the
maintainer's other apps, and keeping a copy per app means every accessibility fix (#118, #124) has to
be ported by hand.

[kern](https://github.com/Mozra-the-great/kern) (`@mozra-the-great/kern`, Svelte 5,
GPL-3.0-or-later, no runtime dependencies) is the maintainer's shared kit. It has its own maintainer
agent and release process. Its theme `code` is drawn from this repository's `docs/design`; the
readiness programme of kern#60 (released in v0.2.0 to v0.11.0, aligned item by item in v0.12.0) closed
every gap the 2026-11-19 analysis found: tests with a coverage ratchet above 95 %, axe and keyboard
suites in every theme variant, forced colours, a machine-readable theme source with a drift check
against `docs/design`, visual regression of our components' look, and the Svelte path tested under a
policy with `style-src 'self'` and no `'unsafe-inline'` (kern#125, v0.12.2).

kern is not on the npm registry (the name `kern-ui` there belongs to someone else, kern#19). Each
release attaches a tarball plus its sha256 and sha512.

## Decision

1. **The base components come from kern.** New generic pieces go to kern as issues, not into
   `src/ui` (CLAUDE.md, "Tools"). The components of `src/ui` are replaced one or a few per pull
   request by their kern counterparts (mapping in kern's `docs/consumer-guide.md`, "Umstieg von
   stuffcloud", and the readiness comment on #121). `src/ui` is removed when the last one is gone;
   #121 stays open until then.
2. **Consumed as a pinned release tarball through pnpm.** `web/apps/web/package.json` names the
   release URL (`https://github.com/Mozra-the-great/kern/releases/download/vX.Y.Z/mozra-the-great-kern-X.Y.Z.tgz`),
   and `pnpm-lock.yaml` holds the same URL with its `integrity: sha512-…`. `pnpm install
   --frozen-lockfile` (CI, Docker build, license gate) fails when the file behind the URL changes.
   Before a version is pinned its sha512 is checked against the release notes ("Integrity") and the
   attached `.sha256`/`.sha512` files, as kern's consumer guide describes. No git dependency (it
   pins a commit, not content, and builds with kern's dev dependencies), no registry, no token.
3. **One theme, dark only.** The app imports `@mozra-the-great/kern/themes/code.css` (base tokens
   plus the Code brand only; kern's tests prove no other brand lands in it) and sets
   `data-theme="code"` on `<body>` (not `<html>`: the theme gives its element a px font size, which
   on the root would override the reader's default size for `rem`). kern's light, paper and contrast
   variants of `code` are not used: the UI is dark only (SPEC 12). The app's own `src/styles`
   (fonts, generated `tokens.css`, `theme.css`) stays for the app's layout, pages and tools;
   components read only kern's `--k-*` tokens.
4. **kern owns the Code theme; `docs/design` stays the design source.** kern generates the theme
   from `code.tokens.json`, whose every value names its source in `docs/design` (or in this app where
   the design has no value), and its drift check fails when a recorded design value changes. A design
   change here is followed by a kern issue to refresh the theme. Where the sources disagree, the
   design wins (kern `docs/themes.md`, "Code theme source").
5. **Accepted differences.** These remain between kern under `code` and the old `src/ui`, each for a
   reason that holds in every theme (kern `docs/themes.md`, "Remaining differences", #111), and are
   accepted here: the Modal keeps a visible close button; Progress shows its label unless `hideLabel`
   (our bare bar is `hideLabel`); the Toaster position is a prop (we pass `bottom-left`); the Tabs
   edge fades only while tabs are hidden behind it; FileDrop's edge turns solid as well as pink while
   dragging (a cue that does not rely on colour); FileDrop's picker is the secondary button; under
   forced colours the field error icon, the toast tone dot and kern's checkbox are drawn. The Modal
   follows the design's dialogs S and T (520 px, 32 px heading), not the old `Dialog.svelte`.
6. **Updates by hand, one version per pull request.** Dependabot cannot follow a URL dependency, so
   a bump is a pull request that: reads kern's `CHANGELOG.md` from the old to the new version (under
   1.0 a minor version may break, marked **BREAKING:**; patch versions never do), runs
   `pnpm --filter @stuffcloud/web add <new URL>`, checks that the diff is exactly one new URL in
   `package.json` and one new URL plus `integrity` in the lockfile, checks that sha512 against the
   release notes, regenerates `docs/THIRD-PARTY.md`, and passes the full `build` check (unit tests,
   Playwright with the axe gate in Chromium and Firefox). A breaking change is migrated in the same
   pull request. One copy of kern per app (`pnpm why @mozra-the-great/kern`).
7. **What stays local.** The app shell, router, pages, `ToolFrame`, the tool registry, the PDF
   engine and everything else only stuffcloud knows; the fonts (kern ships none); the mascot art in
   `docs/design` and the animation benchmark (`bench/`, ADR 0008), which measures runtime variants
   rather than a component. Each local test stays until its component is migrated, and is removed
   only where kern's test (kern `docs/testing.md`, "stuffcloud mapping") covers the same behaviour;
   app-level checks (axe on every state, keyboard walks, i18n catalogues, privacy check) always stay
   here and run against the kern components. Texts are passed from our catalogues as props; kern's
   own English defaults are never shown.

## Consequences

- Positive: one implementation of each base component, tested in kern (behaviour, axe, keyboard,
  forced colours, visual regression, strict CSP) and here (app states, both browsers). Fixes reach
  every app with a version bump instead of a port.
- Positive: the license gate covers kern like any npm package; it is GPL-3.0-or-later, already on
  the allow list of `scripts/ci/license-policy.toml` and `deny.toml`, so neither changes.
  `scripts/ci/npm_licenses.py` now reads tarball entries of the lockfile (key `name@<url>`, version on
  its own line) and fails on any entry key it does not understand, so a tarball dependency cannot slip
  past the completeness check; `docs/THIRD-PARTY.md` links such a package to its release, not to the
  registry.
- Negative: an external dependency on a kit with its own release cadence. A breaking minor version
  before 1.0 costs a migration here; kern's changelog marks each one.
- Negative: no automatic update pull requests. New kern releases are seen through kern's
  release notifications and the issues kern's agent opens here; a bump follows decision 6.
- Negative: the CSP of the app must keep `style-src 'self'` working for the Svelte path; kern's
  custom elements (`@mozra-the-great/kern/elements`) would need `'unsafe-inline'` and are therefore
  not used. Vite must not inline kern's assets as `data:` URIs (`assetsInlineLimit: 0` stays).

## Open points

None.

## Alternatives considered

- **Keep `src/ui` and port fixes by hand**: rejected; every fix lands twice and the copies drift (the
  #118 and #124 fixes had to be ported to kern by hand already).
- **Git dependency (`github:Mozra-the-great/kern#vX.Y.Z`)**: pins a commit, not the content, and
  runs kern's build with its dev dependencies at install time; the tarball with `integrity` is
  stricter and simpler.
- **Vendoring kern's sources into this repository**: no single source, no release notes to follow,
  and kern's tests would not run on the copy.
- **kern's custom elements instead of the Svelte package**: they need `style-src 'unsafe-inline'`
  (each element puts a `<style>` into its shadow root) and bring their own runtime; the app is
  Svelte already.

## Addendum: kern 0.13.1 (2026-11-26, #121, PR #183)

Decision 3 put `data-theme="code"` on `<body>` because kern's theme rule gave the themed element a px
font size, which on `<html>` would have frozen every `rem` at 16 px, and because the Code theme set a
fixed line height of 1.5 that the app overrode with `body[data-theme] { line-height: normal }`. Both
were kern defects found by this migration, and kern 0.13.0 fixed them: the root takes the reader's
default size (`calc(var(--k-root-scale) * 1rem)`, kern#144) and the Code theme's line height is
`normal` like the design's (`--k-leading-body`, kern#145). The original text above stays as the record
of the decision at the time; since 0.13.1 the app sets `data-theme="code"` on `<html>` and carries
neither workaround. The unnamed `<section>` around the search `Modal` (kern#154, fixed in 0.13.1: the
title row and footer are `role="none"`) went with them.

## Addendum: Checkbox and Textarea, `src/ui` removed (2026-11-26, #121, PR #185)

The last base components moved with kern 0.13.1: `Checkbox` (the box is its own hit target, kern#150, so
Playwright's `check()` works) and `Textarea` (reads the Code field tokens, kern#149); `src/ui` no longer
exists. One more difference is accepted under decision 5: a text area with `rows="1"` is 48.5 px high in
kern against the 52 px of the old `.sc-field` (no tool uses one row; from two rows on the heights agree).
Field errors are `role="alert"` in kern; a tool that already says the same message in its own status
region passes `announce={false}` (kern#148), and `tests/field-announce.test.ts` proves a screen reader
hears each error once. The app-local pieces that kern also has are not `src/ui` components; they move in later packages (see the next
addendum) and are tracked in #121.

## Addendum: app-local building blocks (2026-11-26, #121, PR #187)

Six of the app-local candidates moved to kern 0.13.1; the copies and the tests kern's own suite covers
(`tests/dom/skiplink.test.ts`, `tests/dom/online-status.test.ts`, `tests/unit/announcer*.test.ts`,
`tests/unit/download.test.ts`, `tests/dom/downloadbutton.test.ts`, `tests/components/visually-hidden.test.ts`;
kern `docs/testing.md` has no row for them yet) are gone. App-level checks stay: the shell test walks the
skip link and the offline notice, the e2e specs run axe and the keyboard gates, and a helper
(`tests/download-capture.ts`) reads the file behind the clicked download link.

| App-local | kern | Notes |
| --------- | ---- | ----- |
| `SkipLink` | `SkipLink` | `label` from the catalogue. kern moves focus to the target and gives it a temporary `tabindex="-1"`. |
| `LiveAnnouncer`, `announcer.svelte.ts` | `LiveAnnouncer`, `announce()` | `Outlet` calls `announce()` (page-wide announcer); the component renders a polite and an assertive region, both always present. |
| `OnlineStatus`, `OfflineNotice` | `OnlineStatus` (`bind:online`) | Title, text and the "back online" announcement come from the catalogue (`offline.title`, `offline.hint`, new `offline.back`). The live region is mounted before it, so a page that opens offline is announced too. |
| `CopyButton` | `CopyButton` | `src/app/CopyButton.svelte` stays as a thin wrapper: it passes the label and shows the confirming toast. kern's own spoken messages are set to `''` so a copy is announced once (by the toast region). |
| `download.ts` | `saveBlob`, `saveText`, `DownloadButton` | `src/app/DownloadButton.svelte` is the same kind of wrapper (secondary, small, visible label, texts from the catalogue). QR keeps calling `saveBlob`/`saveText` because it reports through its own status line. |
| `.visually-hidden` | `VisuallyHidden` | diff, MAC, subnet, timestamp. |

Accepted differences (decision 5): the copy button is an icon button whose accessible name stays the
tool's label ("Copy HEX"); the visible word "Copy" is gone, the icon turns into a check mark for two
seconds, and kern falls back to a hidden text area when the Clipboard API is refused. A download button
now carries an icon and says "Download started" or "Could not save the file." in a live region (new keys
`tool.downloadStarted`, `tool.downloadFailed`); kern cleans the file name (no path, no reserved Windows
names) and keeps the object URL for one second instead of one tick. The offline notice uses kern's
look (tokens, forced colours). Nothing leaves the browser: `saveBlob` is an object URL and a clicked link
as before, and the tools' source scan still covers every tool.

Still local, waiting for the operator's decision (SF18): `ToolStatus` (kern's `StatusMessage` is neutral
instead of green and 75 selectors depend on `.tool-status`), `ReorderList` and `PageGrid`
(`SortableList`, `SelectGrid`) and `Sticker` (`Mascot` with code art). `src/pdf/LiveStatus.svelte` keeps its
two regions with `ToolStatus`.

## Addendum: reorder list and page grid (2026-11-26, #121, PR #195)

The merge tool's file list is kern's `SortableList`; `src/pdf/PageGrid.svelte` is a thin wrapper around
kern's `SelectGrid` (page ids and a `Set` mapped to kern's keys, the thumbnail on a canvas, the page
number, texts from the catalogue). This replaces the "still local" sentence about `ReorderList` and
`PageGrid` in the app-local addendum; `ReorderList.svelte`, `grid-nav.ts` and their duplicated tests are
gone (kern's `tests/dom/sortablelist.test.ts`, `tests/dom/selectgrid.test.ts` and `tests/unit/reorder.test.ts`
cover the same cases). Accepted difference: kern's list buttons are ghost buttons. Gap found on the way: kern#175 (the
grid threw when its last item went away), fixed in kern 0.14.0.

## Addendum: kern 0.13.4, short visible labels (2026-11-26, #121, PR #193)

kern 0.13.2 to 0.13.4 are additions and fixes only (pill-tab overflow kern#159; `accessibleLabel` on
`CopyButton` and `DownloadButton` kern#166; `copyAccessibleLabel` on `Code` and `CodeBlock` kern#168).
The two accepted differences of the previous addendum that came from the missing feature are gone: the
copy button shows the word "Copy" again (it is no longer an icon-only button; the icon stays next to the
word and turns into a check mark for two seconds), and a download button shows "Download", as in the
design. The tool's longer label ("Copy HEX", "Download result") is the accessible name, so a screen reader
still hears which value a button belongs to; `tests/button-names.test.ts` checks in both languages that
every such name contains the visible word (WCAG 2.5.3 Label in Name), which kern documents but does not
check. The gallery's code block uses `copyAccessibleLabel`.

## Addendum: status lines (2026-11-26, #121, PR #194)

`ToolStatus` is gone: the result and error line of every tool is kern's `StatusMessage` (`kind` status or
alert; rendered from the first paint, empty, so a screen reader has the region before its first text),
and so are the two regions of `src/pdf/LiveStatus.svelte`, which keeps its job (both regions always
present, the error in a box). This replaces the "still local" sentence about `ToolStatus` and `LiveStatus` in
the previous addendum. The result line is green as designed through `tone="ok"` (kern#173, filed by this
package, released in kern 0.14.0; until then one local rule did it). The tests and e2e specs no longer
select `.tool-status`: they use role plus the attribute `data-tool-status`, because kern's field errors are
`role="alert"` too and a role alone would also find them. kern's alert colour (`--k-danger`, `#ff4f8b`) is
the old `--pink2`.

## Addendum: stickers (2026-11-26, #121, PR #196)

`Sticker` is kern's `Mascot` with code art (`tool-stickers/sticker-<name>`), still and decorative, which
replaces the "still local" sentence about `Sticker` in the app-local addendum. The pixel grid is kern's
(`CODE_ART`, checked against the viewBox of every design file by a test), the SVG files stay in
`docs/design/prototypes` and are served by the app's own glob (decision 7: the art is the design's).
Accepted difference: `Mascot` draws at a whole-number scale, so a sticker is 44 to 50 px high (the scale
nearest to the old 48 px) with crisp pixels instead of a stretched 48 px image.

## Addendum: kern 0.14.0 (2026-11-26, #121, PR #198)

kern 0.14.0 closes the three gaps this package filed or met: `StatusMessage tone="ok"` (kern#173),
`SelectGrid` with an emptied list (kern#175) and a closed left edge of `TileGrid` (kern#172, the one
**BREAKING** item). The two grids of the app (tools page, gallery) have free space on their left, so the
new line shows once and nothing is set; a grid flush against a bordered container would set
`--k-tile-grid-left-w: 0`.

## Addendum: final state of the migration (2026-11-26, #121, PRs #169 to #198)

The package of #121 is done. Every base component that stuffcloud had in `src/ui` and every app-local
candidate listed in the app-local addendum now comes from kern 0.14.0: Button, Card, Checkbox, Textarea, Input,
Select, FileDrop, Tabs, TabLinks, Tile, TileGrid, Progress, Modal, Toaster, CodeBlock, CopyButton,
DownloadButton, SkipLink, LiveAnnouncer, OnlineStatus, VisuallyHidden, StatusMessage (the result, error and PDF
status lines), SortableList (the merge file list), SelectGrid (the page grid of the PDF tools) and Mascot (the
stickers). `src/ui` is gone, and so are `ToolStatus`, `ReorderList`, `grid-nav.ts` and their duplicated tests. The
tool budgets went up by a few hundred bytes for the kern code (`docs/PERFORMANCE.md`, "Raised since").

What stays local, and why (decision 7):

| Local | Why it stays |
| ----- | ------------ |
| `Shell`, `Header`, `Footer`, `LanguageSwitch`, `SearchDialog`, `Outlet`, `ErrorState`, the router, the pages | The app shell: it composes kern's parts (`Button`, `Modal`, `Input`, `Mascot`, `Progress`, `SkipLink`, `Toaster`) around content only stuffcloud has (navigation, language, the tool search over the registry). |
| `ToolFrame`, the tool registry, `tool-entries.ts` | They read the registry and the capability check; no other app has them. |
| `CopyButton`, `DownloadButton`, `Sticker`, `PageGrid`, `LiveStatus` | Thin wrappers around kern's components that bind the app's texts, toast, art and PDF page model. The behaviour is kern's. |
| `PageThumb`, `thumb-draw.ts`, the PDF engine, workers and pools, ZIP writer | The picture of a page is drawn from a pdf.js bitmap onto a canvas; kern's `SelectGrid` only shows it. The rest is stuffcloud's domain code. |
| Fonts | kern ships none (decision 7). |
| The mascot art in `docs/design`, the animation benchmark (`bench/`) | The design's art (decision 7) and a measurement of runtime variants (ADR 0008). After #199 the art moves to kern. |
| App-level tests: axe on every state, keyboard walks, i18n catalogues, privacy check, button names | Decision 7: they run against the kern components and stay here. |

Not migrated although kern has a counterpart, because #121 covered `src/ui` and the listed app-local pieces only:
the result tables of eleven tools are plain `<table>` elements with row headers and a caption (kern `Table`,
`DataTable`), the cron tool's time zone list is a `Select` (kern `Combobox`), the colour tool uses
`<input type="color">` (kern `ColorPicker`), and the header's phone menu is a hand-made button (kern `Navbar`). They
work, are tested and accessible as they are; each swap changes the markup of a tool and its tests and needs its own
look at the size budgets, so they are follow-up work (issue [#202](https://github.com/Mozra-the-great/stuffcloud/issues/202)), not part of this
decision.

## Addendum: kern is the design source (2026-11-26, #199)

[ADR 0016](0016-kern-is-the-design-source.md) replaces decision 4: `docs/design` is no longer the design
source but a frozen reference, kern's `code` theme is binding, and the app takes its tokens from kern's
`--k-*` directly (no generated `tokens.css`, no `pnpm tokens`). The text above stays as the record of
the decision at the time.

## Addendum: kern 0.16.0 (2026-12-02, #121, #199, #202, PR #206)

kern 0.15.0 (2026-11-26) and 0.16.0 (2026-12-02) are additions only; neither marks a **BREAKING** item, and the
bump needed no code change. The tarball's sha256 and sha512 were checked against the release notes ("Integrity") and
the attached `.sha256`/`.sha512` files, the diff is one URL in `package.json` and one URL plus `integrity` in the
lockfile, the license gate passes (GPL-3.0-or-later, no runtime dependencies) and `docs/THIRD-PARTY.md` follows.
No size budget moved. What the two releases give the follow-up packages:

- #199 part 2a: `--k-bg-stage` (0.15.0, kern#188), `stage` on `Mascot` and `Sticker` (0.16.0, kern#194), the theme texts
  catalogue (0.15.0, kern#185), the season and special-day sets (0.16.0, kern#184).
- #202: `rowHeader`, `labelHidden` and `span` on the table columns (kern#198, #199, #200), `ColorPicker field={false}`
  (kern#201) and `Navbar actionsInMenu` (kern#202), all in 0.16.0.

## Addendum: pixel art from kern (2026-12-02, #199 part 2a, PR #207)

Decision 7 kept the mascot art in `docs/design` ("the design's art"); with kern 0.15.0 and 0.16.0 that exception is
gone. The nine mascots, the 42 tool stickers, the logo and the QR code's mascot are read from
`@mozra-the-great/kern/assets/code` (files byte-identical to `docs/design/prototypes`, which stays as the frozen reference
of ADR 0016): `src/app/mascots.ts` and `src/app/stickers.ts` glob the installed package and Vite emits each file with a
hashed name, as before (`assetsInlineLimit: 0`, same-origin images only). `Sticker.svelte` still draws kern's `Mascot` with
code art: kern's `Sticker` comes with a catalogue module that every tool page would download through `ToolFrame` (about 2.7
KiB gzip, 19 size budgets over; kern#208). The stage panel behind a mascot is `--k-bg-stage` (kern#188), so the last
app-local token (`--sc-stage`) is gone. The web build and the dev-stack image no longer copy `docs/design/prototypes`.
Not taken: the theme texts and the season sets (kern#184, #185). The app has no season layer, and SPEC 12 puts it behind an
admin setting, which is its own package (SF23).
## Addendum: result tables from kern's Table (2026-12-02, #202, PR #209)

kern 0.16.0 closes the three gaps the table migration was waiting for (kern#198 row headers, kern#199 a visually hidden
column header, kern#200 `colspan`). Thirteen tables in ten tools are kern's `Table` now: the colour contrast, cron runs, JWT
times, MAC detail and list, regex matches, the three subnet tables, timestamp, units, URL parts and parameters and the
user agent result. The row label is a real row header (`th scope="row"`, role `rowheader`), the copy-button columns have a
header that only assistive technology reads, a MAC line that cannot be read is one cell over the rest of the row (`span`),
and every table has a caption (hidden where the section heading says the same). The two diff tables stay plain markup:
they are the lines of two texts with markers, not data with columns.

Accepted differences (decision 5): the table sits in kern's raised box with its header band and hover row; a table with
copy buttons turns into cards on a phone (`stack`, so the buttons stay reachable at 320 px), the others stay tables and
scroll inside their box when they are wider than the screen. Two things were needed around it: the tool's own box no longer
widens the page for a wide table (`ToolFrame`: `min-width: 0; max-width: 100%`), and a local rule `.k-table { position:
relative }` keeps the hidden header text inside the scroll box (kern#209, delete when it ships). The size budgets of nine
tools went up by 5 to 7 KiB (`docs/PERFORMANCE.md`): kern's `Table` is its own chunk of 2.4 to 2.9 KiB gzip that each of them
loads.

## Addendum: header from kern's Navbar (2026-12-02, #202, PR #210)

The header's phone menu was the last hand-made piece listed in the final addendum. kern 0.16.0's `Navbar` has the
`actionsInMenu` prop this app asked for (kern#202), so `Header.svelte` is a `Navbar` with the brand as a snippet, one
link (`items`) and the search button and the language switch as the `actions` snippet; below its 720 px breakpoint they
move into the menu panel under the link. The snippet's `close` closes the panel before the search dialog opens. Accepted
differences (decision 5): the bar is kern's raised bar without the design's cell borders; the menu button has one name
(`nav.menu`: "Menu", the state is `aria-expanded`) instead of "Open menu" and "Close menu"; a menu opened by keyboard puts
the focus on its first link, because kern's panel comes before the button in the DOM; the breakpoint is 720 px of the
bar's width, not 760 px of the window. The shell test and the e2e specs follow, and a new spec checks one row (at most
96 px) at 320 px with search and language inside the menu.
## Addendum: colour picker from kern's ColorPicker (2026-12-02, #202, PR #211)

The colour tool's `<input type="color">` is kern's `ColorPicker` with `field={false}` (kern 0.16.0, kern#201): only the
swatch button and the panel, because the text field next to it is the tool's own and reads every notation the picker does
not (named colours, `hsl()`, `oklch()`). `ColorField.svelte` passes the colour as `#rrggbb` and takes the committed value
back through the tool's parser (`rgbFromPicker`); the panel's labels come from the catalogues (`color.picker.area`,
`.areaText`, `.hue`), and `areaText` leaves out kern's `{color}` placeholder, whose names are English only. Accepted
differences (decision 5): kern's panel replaces the browser's own dialog (the same in every browser and testable in jsdom,
with the keyboard), the colour is committed when the visitor settles on it instead of on every `input` event, and the button
is named "Pick a colour, #3a7bd5" (label plus value). The `color` budget went up to 34 KiB for the picker
(`docs/PERFORMANCE.md`).

## Addendum: final state of the follow-up #202 (2026-12-02, PRs #205 to #211)

The paragraph "Not migrated although kern has a counterpart" of the final addendum is closed. With kern 0.16.0 (the bump is
PR #206; kern#198 to #202 shipped in it) every item of #202 is done: the time zone list of the cron tool is kern's `Combobox`
(PR #205), thirteen result tables are kern's `Table` (PR #209), the colour tool's picker is kern's `ColorPicker` (PR #211) and
the header is kern's `Navbar` (PR #210). Each addendum above names what was accepted as a difference. What is still plain
markup on purpose: the two diff tables (the lines of two texts with change markers, not data with columns). Nine tool
budgets went up for the kern chunks (`docs/PERFORMANCE.md`), each by the SF20 rule. Two kern issues came out of it and wait
for kern: kern#208 (its `Sticker` pulls a catalogue chunk of about 2.2 KiB gzip, so the app keeps `Mascot` with code art) and
kern#209 (the hidden header text of a scrolling table escapes its box; one local rule in `theme.css` until it ships).

## Addendum: kern 0.16.1 (2026-12-02, kern#208, kern#209, PR #215)

kern 0.16.1 is a patch release (no **BREAKING** item). The tarball's sha256 and sha512 were checked against the release
notes ("Integrity") and the attached `.sha256`/`.sha512` files, the diff is one URL in `package.json` and one URL plus
`integrity` in the lockfile, the license gate passes and `docs/THIRD-PARTY.md` follows. What it changes:

- `Sticker` imports only `sticker-art.ts`, not the category tables (kern#208).
- A visually hidden column header or caption no longer widens a table that scrolls sideways: `.k-table` is
  `position: relative` itself (kern#209), so the app's local copy of that rule can go (PR #217).

## Addendum: kern's Sticker stays out, the table rule is gone (2026-12-02, kern#208, kern#209, PR #217)

With kern 0.16.1 the local `.k-table { position: relative }` rule is removed from `theme.css` (kern#209): the 320 px
reflow checks of the end-to-end suite (34 specs, all tools) and the whole Chromium suite (372 tests) pass without it.

`Sticker.svelte` keeps kern's `Mascot`. kern's `Sticker` was tried again with 0.16.1 (still, no `stage`; Vite 8.3.8 with
Rolldown 1.2.19): the category tables are gone from its chunk, but the sticker names and grids stay, a chunk of its own
that every tool page loads through `ToolFrame` (the app's `Mascot` and `CODE_ART` are already in the shell). Per-tool script
growth, gzip: 1180 to 1290 B in `pnpm perf:build` (all budgets hold there), 1309 to 1445 B in the production build that
`tests/build-output.test.ts` makes. The test is the stricter gate: eleven tool budgets are exceeded there (base64, cron, diff,
hash, json-formatter, lorem, password, pdf-pages, sql-formatter, textops, uuid; by 146 to 1030 B). The rule of the task was
to adopt it only if the budgets hold, and not to raise budgets for it, so the app keeps `Mascot`; the numbers went to kern#208.
The rendering was identical (screenshots of the tool list and two tool pages, 1280 and 320 px, both colour schemes,
byte-identical), so the switch is a size question only, and `stage` (the panel and outline behind a sticker) is a separate
design question (SF27).

## Addendum: kern's Sticker on the stage, kern 0.16.3 (2026-12-04, SF27, SF28, kern#208, PR #229)

Operator decisions of 2026-12-02: SF27 option b (`stage` in the tool tiles and in the header of every tool page) and SF28
option b (use kern's `Sticker` and raise the affected tool budgets). This supersedes the two earlier decisions to keep
`Mascot` for stickers (PR #196, PR #217).

- kern 0.16.3 (0.16.2 made `Sticker` cheaper for an app whose shell has `Mascot` and `CODE_ART`: kern#208; 0.16.3 only
  moves kern's own dev dependency to Svelte 5.59.2). The tarball's sha256 and sha512 were checked against the release notes
  and the attached `.sha256`/`.sha512` files; the diff is one URL in `package.json` and one URL plus `integrity` in the lockfile.
- `src/app/Sticker.svelte` draws kern's `Sticker` with `stage`: the `--k-bg-stage` panel and the theme's outline (Code: 2 px)
  around the silhouette. The file (`assets/code/tool-stickers`, same origin, hashed name), the whole-number scale and the
  grids (`CODE_ART`, already in the shell) are as before. Tile and header both use the one component.
- The look changes on purpose: each sticker stands on a violet square panel with a light outline. A sticker is 28 px
  wider and higher (the panel's padding of 12 px plus the 2 px outline on each side), so a tool tile and the header of a tool
  page are about 28 px higher; nothing overflows at 390 px (the end-to-end reflow checks cover 320 px). The app ships kern's
  Code theme only, so light and dark colour schemes look the same.
- Cost: about 1.2 to 1.3 KiB gzip per tool page (the component, about 0.7 KiB, and its stage CSS, about 0.5 KiB), shell
  +36 B. Eleven tool budgets went up for it (`docs/PERFORMANCE.md`).

## Addendum: kern 0.18.0, the selection frame (2026-12-09, kern#233, PR for #19)

kern 0.18.0 adds `SelectionFrame` and the pure geometry of a selection rectangle (`clampRect`, `moveRect`, `dragCorner`,
`setSide`, `stepSide`, `centredRatioRect`, `wholeRect`, `isSelectionRect`); it has no **BREAKING** item. The tarball's
sha256 and sha512 were checked against the release notes ("Integrity") and the attached `.sha256`/`.sha512` files, the
diff is one URL in `package.json` and one URL plus `integrity` in the lockfile, and `pnpm why` finds one copy. The image
editor (ADR 0019) uses it in place of the crop frame it first had of its own (a kern candidate until then): the frame is
`decorative` (the number fields are the keyboard route), the geometry of the crop rectangle is kern's, and only the orientation
group, the presets, the plan and the resampling stay local. Because the editor's worker imports the geometry, the worker
build runs the Svelte plugin too (kern's index file re-exports the components).

## Addendum: kern 0.19.0, the code field and the layout widths (2026-12-23, kern#246, kern#250, #382)

kern 0.19.0 closes the two gaps the account pages had filed. The tarball's sha256 and sha512 match the release's
checksum files and the `integrity` in the lockfile; the diff is one URL in `package.json` and the lockfile entry.

- `CodeField` with `groups={[3, 3]}` replaces the plain input for the six digits in its two places: `CodeStep` (login,
  password change and every confirmation of an older session) and the set-up of the authenticator app. It stays one real
  input with one label. It does not send the form when the last digit is there: the visitor presses Enter or the button.
  Characters that are not digits are dropped as they are typed. Recovery codes keep the `Input`.
- `--k-width-form`, `--k-width-content` and `--k-width-page` replace `--sc-form-width`, `--sc-content-width` and the same
  widths written as numbers in the shell and in 21 tools. No app-local token is left. The content width of the account and
  admin pages was 40rem and is 760px now, so lists there are wider; the recovery codes keep their two columns.
- The **BREAKING** items concern the custom elements, which the app does not use, and Enter with invalid text in
  `ColorPicker` and `NumberInput`: both are used only outside forms here, so nothing changes.

## Addendum: kern 0.20.0, forms with unreadable text and a smaller shell (2026-12-24, kern#252, kern#254, kern#257, kern#260)

The tarball's sha256 and sha512 match the release's checksum files and the `integrity` in the lockfile; the diff is one URL in
`package.json` and the lockfile entry.

- **BREAKING** for forms: text that is no number, date or colour makes `NumberInput`, `DatePicker` and `ColorPicker` invalid. The app has
  no `DatePicker`, uses `ColorPicker` without its text field, and has both others outside forms only, so no form is held back. The
  number fields of the image editor now carry the browser's message about a wrong number, which shows as a tooltip in some browsers.
  The editor passes it, and the names of the two step buttons, in the language of the page; kern's defaults are English.
- `NumberInput` never reads text as another number: with English numbers `1,5` was 15 and is 1.5.
- `oncomplete` of `CodeField` is not used here: the sixth digit still sends nothing, and `onchange` only takes the error away.
- `ThemeToggle` gets its season button from `setSeason`. `season-layer.ts` imports both from the same package, so the button is there
  as before. `Mascot` no longer brings the season code, which makes the shell's script 1.4 KiB smaller.
- A disabled `Select` is dimmed like the other fields.
- No app-local workaround waited for this release.

## Links

- Issue [#121](https://github.com/Mozra-the-great/stuffcloud/issues/121), kern
  [#60](https://github.com/Mozra-the-great/kern/issues/60) (readiness),
  [#111](https://github.com/Mozra-the-great/kern/issues/111) (alignment),
  [#125](https://github.com/Mozra-the-great/kern/issues/125) (strict CSP),
  [#142](https://github.com/Mozra-the-great/kern/issues/142) (readonly list props),
  [#144](https://github.com/Mozra-the-great/kern/issues/144) (root font size).
- kern `docs/consumer-guide.md`, `docs/themes.md`, `docs/testing.md`.
- [ADR 0007](0007-test-strategy.md), [ADR 0008](0008-pixel-art-animation-runtime.md),
  [SPEC 3](../SPEC.md#3-license-and-reuse-policy), [SPEC 12](../SPEC.md#12-design-and-ux).
