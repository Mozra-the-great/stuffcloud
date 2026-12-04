# ADR 0016: kern is the design source; `docs/design` is a frozen reference

- Status: Accepted
- Date: 2026-11-26
- Decided in: issue [#199](https://github.com/Mozra-the-great/stuffcloud/issues/199) (operator
  decision of 2026-11-26), kern companion issue
  [kern#181](https://github.com/Mozra-the-great/kern/issues/181), [SPEC 12](../SPEC.md#12-design-and-ux)
- Supersedes: decision 4 of [ADR 0014](0014-frontend-components-from-shared-design-kit.md) ("`docs/design`
  stays the design source") and the generated `tokens.css` of its decision 3. The rest of ADR 0014 (the
  components come from kern, the pinned tarball, the dark `code` theme, updates by hand) stays. The art
  and the theme texts of its decision 7 move in a later step (see decision 5); until then that decision
  holds as written.

## Context

Since #121 the UI is built from kern (ADR 0014). ADR 0014 still made `docs/design` the binding design:
kern's `code` theme was aligned with it item by item (kern#111), a drift check in kern failed when a
recorded design value changed, `pnpm tokens` generated `src/styles/tokens.css` from
`docs/design/prototypes/stuff.css`, and the build failed unless the design PDF and its source hash were
rebuilt in every PR that touched the design folder. That made every kern improvement expensive: it had to
be ported back into stuffcloud's mockups, README, tokens and the PDF before it could ship.

## Decision

1. **kern is the design source.** Everything that is not hyper-specific to stuffcloud lives in kern:
   tokens, components, patterns and the `code` theme. The `code` theme still orients on stuffcloud's
   design but no longer has to match `docs/design`; kern may improve it (accessibility, consistency)
   without a port back here.
2. **Tokens come from kern.** The app uses kern's `--k-*` tokens of the `code` theme
   (`<html data-theme="code">`) directly. `pnpm tokens`, `scripts/tokens.ts`, `scripts/gen-tokens.ts` and the
   generated `tokens.css` are gone, and so are the app-local copies of colours, fonts, spacing and
   control sizes (`--bg`, `--mut`, `--pink`, `--space-16`, `--control-h`, ...). A token the app needs that
   kern lacks is filed as a kern issue first (open and closed ones searched; kern is never changed from
   here). Until kern ships it the app keeps a minimal local `--sc-*` token in `src/styles/theme.css` with a
   "waiting for kern#N" comment. There is one today: `--sc-stage`, the violet panel behind the mascot
   ([kern#188](https://github.com/Mozra-the-great/kern/issues/188)).
3. **Contrast is still tested here.** `tests/contrast.test.ts` reads the values the app ships from the
   installed kern package (`dist/themes/base.css`, `dist/themes/brands/code.css`, the dark block) and keeps
   every pair it had: text 4.5:1, indicators 3:1, field borders 3:1 on every surface. kern's own theme
   contrast test covers each theme with its own pair list, not the pairs this app draws, so it does not
   replace this one; a kern bump that weakens a pair fails here. A second test resolves every
   `var(--name)` in the sources to a kern token or a `--sc-*` token, so a renamed or removed kern token
   fails the build instead of silently dropping a style.
4. **`docs/design` and the design PDF are a frozen reference.** They show the intent of the November 2026
   exploration to orient on, not a specification. No rebuild duty, no CI check: the "Design PDF is
   current" step, `source_hash.py` and `pdf-source.sha256`, the "Rebuild design PDF" workflow and its
   deploy-key secret, the PR template box and the CLAUDE.md and CONTRIBUTING rules are removed, and so is
   the PDF build tooling (`docs/design/tools/pdf/`): a frozen document needs no builder, an unmaintained one
   would rot under CodeQL's Python scan without a test or a dependency pin, and git history keeps it. The
   folder's README carries a banner.
5. **Art and theme texts move to kern (second step).** Stickers, mascots (Stuffy and the easter-egg cast),
   season and special-day sets and `THEME-TEXTS.md` are reusable, so they move to kern
   ([kern#182](https://github.com/Mozra-the-great/kern/issues/182) to
   [#185](https://github.com/Mozra-the-great/kern/issues/185)); stuffcloud then consumes them and deletes
   its copies. What stays here is what is truly stuffcloud-only: the page layouts, the tool-category to
   sticker mapping and the app's own copy. kern ships first; until then the files in `docs/design` keep
   working, and an addendum to this record notes the switch.

## Consequences

- Positive: a kern theme change reaches the app through a kern bump alone; no change under `docs/design`,
  no PDF, no token regeneration.
- Positive: one token vocabulary in the whole app (`--k-*`), no second palette to keep in step.
- Negative: the app's look now depends on kern releases. A kern bump can change a token value; the contrast
  test and the unresolved-variable test catch weakened or removed tokens, and the visual diff of the bump
  PR (ADR 0014, decision 6) is the check for the rest.
- Negative: until decision 5 is done, a sticker or mascot change still edits `docs/design` files, but
  without any PDF duty.
- Operator note: the Actions secret `DESIGN_PDF_DEPLOY_KEY` and the repository deploy key behind it are
  unused now and can be deleted.

## Open points

- The art, season sets and theme texts (decision 5) wait for kern's release of #182 to #185 (done: addenda below).
- `--sc-stage` waits for kern#188.

## Alternatives considered

- **Keep the PDF check but make it advisory**: still a duty nobody benefits from; the issue asks for none.
- **Keep the PDF tooling as an unmaintained tool**: the Python code and its unpinned requirements would stay
  under CodeQL for no use; a frozen PDF is not rebuilt. Rejected, deleted.
- **Keep the generated `tokens.css` but source it from kern**: a second copy of kern's values with its own
  drift to guard; kern's tokens are consumable directly.
- **Rely on kern's contrast test alone**: it tests kern's own pair list per theme, not the pairs this app
  draws; rejected (see decision 3).

## Addendum: art and stage token from kern (2026-12-02, #199 part 2a, PR #207)

kern#188 is done (kern 0.15.0): the panel behind the mascot is `--k-bg-stage`, and no app-local token remains
(`--sc-stage` is gone, the token test expects none). The mascots, the 42 tool stickers and the logo are read from
kern's package as well (ADR 0014, addendum "pixel art from kern"). The text above stays as the record of the decision at
the time.

## Addendum: the season layer from kern (2026-12-04, #199, SF23)

The season and special-day sets and the theme texts (decision 5) are used from kern 0.16.3, behind the admin setting SPEC 12
asks for (SF23 answer a):

- **The setting** is an API resource: settings group `appearance`, `season` = `auto` (default) | `off` | one of kern's set ids
  (PR #233). The server keeps the ids as an enum; a web test compares the OpenAPI enum with kern's `SEASON_SETS`, and the
  generated client type must equal kern's `SeasonChoice` (type check), so a kern bump that changes the sets fails CI.
- **The layer** (`src/app/season-layer.ts`) reads the setting with the generated client at start, falls back to `auto` when
  the group was never written or cannot be read (no API behind a static deployment, offline), and calls kern's `setSeason`
  with the art from kern's package (`season-art.ts`, a Vite glob like the mascots) and a `localStorage` key for the visitor's
  switch. kern's `SeasonDecor` draws the backdrop, the strip under the header and the one above the footer; kern's
  `ThemeToggle` sits in the header actions. It loads as its own chunk after the shell (`season.ts`), so the first load does
  not carry it (`docs/PERFORMANCE.md`).
- **Dark only** (SPEC 12): the `ThemeToggle` is used with `themeControl={false}` (kern 0.17.0, kern#228): it shows no
  light/dark switch or menu and never reads or writes the page theme, only its season button with the card and the switch
  that hides the decoration. `size="sm"` makes the button as high as the search and language buttons next to it. (Until
  0.17.0 the header passed the one theme `code`, which gave the same picture by accident of the list length, and a local
  CSS rule for the height and the start margin.)
- **Language:** the season names, the switch label and the theme texts follow the app's language through kern's `de`
  strings and `deThemeTexts` (only the `themeToggle` part of kern's strings is set).
- **Privacy check:** the page's `fetch` of `/api/v1/settings/appearance` (no query, never from the service worker) is the
  one API read the end-to-end privacy check lets through; method, body, origin and content rules still apply
  (`e2e/support/network.ts`). The end-to-end fixture answers it with `off` unless a spec chooses a set.

The decision above is unchanged; with this addendum its decision 5 is done.

**Update, kern 0.17.0 (2026-12-04, SC-D7, kern#228):** the follow-up that this addendum filed is released. The header uses
`themeControl={false}` and `size="sm"`; the one-theme list and the local header CSS rule are gone. The season button's
accessible name is now "{name} (season)" ("{name} (Saison)" in German) while its visible text stays the set name, so a
screen reader says what the button is for and the name starts with the visible label (WCAG 2.5.3). The app keeps kern's
new name (no `setStrings` override); the end-to-end tests use it. `ThemeToggle` also gains one wrapper element
(`div.k-theme-group`), which has no visual effect with only the season button.

## Links

- Issue [#199](https://github.com/Mozra-the-great/stuffcloud/issues/199), kern
  [#181](https://github.com/Mozra-the-great/kern/issues/181),
  [#188](https://github.com/Mozra-the-great/kern/issues/188).
- [ADR 0014](0014-frontend-components-from-shared-design-kit.md), [SPEC 12](../SPEC.md#12-design-and-ux).
