# Accessibility

The target is WCAG 2.2 level AA (SPEC section 12). Accessibility is checked on every pull
request, not at the end: the checks below are part of the required `build` check, in the job
`e2e` (Playwright, both browsers) and in the unit tests (`pnpm test`). **The gate applies to
every new tool and every new page**; a PR that adds one without its spec does not merge.

## The gate

| What                                           | Where                                                                          | Fails the build when                                                                                                            |
| ---------------------------------------------- | ------------------------------------------------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------- |
| axe in the real browser (Chromium and Firefox) | `web/apps/web/e2e/support/axe.ts`, called by `a11y.check(page, '<state>')`     | any rule of the sets `wcag2a`, `wcag2aa`, `wcag21a`, `wcag21aa`, `wcag22aa` or `best-practice` is violated, whatever its impact |
| axe on rendered components in jsdom            | `web/apps/web/tests/a11y-components.test.ts`                                   | the same sets, without the rules that need layout (contrast, target size)                                                       |
| keyboard walk                                  | `e2e/support/keyboard.ts` (`expectKeyboardOnly`), `e2e/specs/keyboard.spec.ts` | a control is not reached by Tab in document order, focus is trapped, a focused control shows no ring or is covered              |
| reflow                                         | `e2e/specs/a11y.spec.ts`                                                       | a page needs a horizontal scroll bar at 320 CSS pixels (WCAG 1.4.10)                                                            |
| reduced motion                                 | `e2e/specs/motion.spec.ts`                                                     | anything animates, transitions with a duration or scrolls smoothly while `prefers-reduced-motion: reduce` is set                |

Zero violations is the bar. Nothing is waved through as "minor", and a rule is never switched
off to get green; a real false positive is excluded for that one element with a comment that says
why, in the spec that hits it. The gate can fail: `specs/a11y.spec.ts` ("the gate can fail"),
`specs/keyboard.spec.ts` ("the checks can fail") and the "setting off" tests of `motion.spec.ts`
prove each check against a page that is broken on purpose.

axe finds roughly a third to a half of the possible problems (names, roles, contrast, structure).
What it cannot judge is written down below and is checked by the tests and by review: focus
order and focus after a change, a sensible name, whether a status is announced.

### What a tool's PR must contain

`pnpm new-tool <id>` already creates `e2e/specs/<id>.spec.ts` with two tests: the page opens with
one `h1` and passes axe, and `expectKeyboardOnly` walks it with Tab alone. Extend it:

- Call `a11y.check(page, '<state>')` after **each state** the tool can be in: empty, with a file,
  working, done, failed, cancelled, with the options dialog open, in German.
- Walk every state with the keyboard: choosing a file, starting, cancelling and downloading work
  without a mouse (`expectKeyboardOnly`, plus `page.keyboard.press` for the tool's own keys).
- A result that appears after work (done, failed, a digest, a count) goes into a live region
  (`role="status"`, or `role="alert"` for an error) that exists in the page **before** it has text.
- Progress uses kern's `Progress` with `hideLabel` (`role="progressbar"` named by its label, which is not painted); an indeterminate bar has no value.
- Every control has an accessible name from the message catalogue in both languages; icon-only
  buttons have an `aria-label`; colour is never the only carrier of meaning.
- A decorative picture is `aria-hidden` / `alt=""`; a meaningful one has a text alternative
  (`Mascot` takes `label`). Mascots never speak.
- Touch targets are at least 24 CSS pixels (axe `target-size`, WCAG 2.5.8) and 44 px by design
  on phones (SPEC 12).
- A tool never starts an animation of its own that ignores `prefers-reduced-motion`. The global rule
  in `theme.css` switches CSS animations and transitions off; script-driven motion
  (`requestAnimationFrame`, Web Animations) must check `matchMedia('(prefers-reduced-motion: reduce)')`.

Run it locally from `web/` with `pnpm e2e` (once: `pnpm --filter @stuffcloud/web exec playwright
install chromium firefox`; see `web/apps/web/e2e/README.md`).

## Keyboard map

Everything the app does is reachable with the keyboard alone. No shortcut is a single character
key (WCAG 2.1.4); the one global shortcut uses a modifier.

### Everywhere

| Keys                | Effect                                                                                                                         |
| ------------------- | ------------------------------------------------------------------------------------------------------------------------------ |
| `Tab` / `Shift+Tab` | Next / previous control, in document order. The first stop on every page is the skip link.                                     |
| `Enter`             | Follows a link, presses a button.                                                                                              |
| `Space`             | Presses a button, toggles a checkbox.                                                                                          |
| `Ctrl+K` / `Cmd+K`  | Opens the tool search (focus goes into the search field).                                                                      |
| `Esc`               | Closes the open dialog and returns focus to the control that opened it; closes the phone menu and returns focus to its button. |

### Page structure

- **Skip link** ("Skip to content"): first Tab stop; `Enter` moves focus to `<main>`.
- **Landmarks**: `header` (banner), `nav` (main navigation, categories), `main`, `footer`
  (contentinfo), the search form (`role="search"`) and the notification region.
- **One `h1` per page**, the page's name; it is also the target of the focus move (below).
- **Header**: brand link, Tools, Account, search button (`Ctrl+K`), language switch and, while a season set is
  active (SPEC 12), kern's season button (`aria-expanded`; `Enter` opens its card with the facts and the
  switch that hides the decoration, `Esc` closes it and returns focus to the button). On a phone the links,
  the language switch and the season button sit behind the menu button, which is the only header stop. The
  decoration itself is `aria-hidden`, takes no focus and no pointer events.

### Components

| Component                               | Keys                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| --------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Tabs (`role="tablist"`)                 | One Tab stop (the selected tab). `ArrowRight` / `ArrowLeft` select and focus the next / previous tab and wrap around; `Home` / `End` the first / last. `Tab` leaves the list for the panel.                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| Tab links (category navigation)         | Ordinary links: `Tab` between them, `Enter` to follow; the current one has `aria-current="page"`.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               |
| Dialog (native `<dialog>`, modal)       | The page behind is inert. `Tab` and `Shift+Tab` cycle through the dialog; `Esc` or the close button closes it; focus returns to the opener.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| Search dialog                           | Opens with `Ctrl+K`; the search field has focus. Typing filters; `Enter` opens the first hit; `Tab` reaches the hits (links).                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| Language switch                         | Two toggle buttons (`aria-pressed`); `Enter` / `Space` switch at once, focus stays on the button.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               |
| File drop zone                          | The "Choose files" button is the keyboard route (`Enter` / `Space` open the file picker); drag and drop is an extra, never the only way.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| Toast                                   | A dismiss button per toast; the toast pauses its timer while it is hovered or focused.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| Page grid (`role="listbox"`, PDF tools) | One Tab stop (the current page). Arrow keys move between pages (Up/Down by a row, `Home`/`End`, `PageUp`/`PageDown`); `Space` or `Enter` selects, `Shift`+arrow or `Shift`+`Space` extends the selection, `Ctrl+A` selects all, `Esc` clears. Where pages can be reordered, `Alt`+arrow moves the focused page; the buttons of the toolbar do the same for the selection.                                                                                                                                                                                                                                                       |
| Reorder list (`SortableList`, merge)    | Each item has "up", "down" and "remove" buttons with the item's name; the focus stays on the pressed button (or its partner when it is disabled at the end of the list). Drag and drop is an extra.                                                                                                                                                                                                                                                                                                                                                                                                                             |
| Crop frame (image editor)               | kern's `SelectionFrame` with `decorative`: a picture of the crop for the eyes, hidden from assistive technology, no tab stop, dragging it is an extra. The keyboard and single-pointer route is four number fields (left, top, width, height) and the crop presets; a committed change is announced ("Crop area: ..."). On a device with a touch screen (`(any-pointer: coarse)`) the frame lies still, so a swipe over the preview scrolls the page; the checkbox "Move the frame by touch" (a tab stop, off by default) lets it take the finger. A mouse or a pen that hovers over the preview drags it without the checkbox. |
| Code block                              | The copy button; its result is announced.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| Progress bar                            | Not a control; read through its role, name and value.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |

## Focus management

- **After a navigation** the router moves focus to the new page's `h1` (`tabindex="-1"`), scrolls
  to the top, sets `document.title` and announces "Navigated to ..." in the polite live region.
  Not on the first load (a screen reader reads the page itself) and not on a change of the query
  string only. Wait for the first render before you navigate in a test: a navigation before it
  counts as the first load.
- **Back / forward** do the same.
- **A page that fails to load** is replaced by the error page; its `h1` takes the focus, and
  "Try again" brings the focus to the next page's `h1`.
- **Dialogs** are kern's `Modal`, a native modal `<dialog>`: focus moves in when it opens, the
  background is inert and does not scroll, `Esc` closes, and the browser returns focus to the opener.
- **Menus** (phone menu): the button has `aria-expanded` / `aria-controls`; `Esc` closes and returns
  focus to the button; a navigation closes it.
- **Tool results**: when a tool replaces content the visitor is looking at (an error page, a result
  panel that takes the place of the form), move focus to the new content's heading; when it only
  adds a result next to the controls, announce it in a live region and leave focus where it is.
- **Sign-in** (`/login`): the second step takes the place of the password form in answer to the visitor's own
  submit, so the focus goes into its one field, and to the login name after "Start again". A missing field takes
  the focus on submit; after wrong credentials it is in the emptied password field. The message is one
  `role="alert"` region that is on the page from the start and is emptied before each attempt, so the same message is
  read again. When a button was disabled during a request, it gets the focus back.
- **Focus is visible and not covered**: every focusable element shows an outline or ring
  (`theme.css`, `:focus-visible`); sticky or fixed elements never sit on top of the focused one.
- **Registration and password pages** (`/register`, `/password-reset`, `/account/password`): the focus goes to the first field
  to correct, whether the page or the server found it, and a password the server refused is emptied. When the form gives
  way to an answer (a reset link was requested), the focus goes to the heading of the answer; when it gives way to the
  code of the second factor, into the code field, and back into the form after "Start again". Every other refusal is
  text in the alert region of the page, and the focus stays on the button.
- **Second factor** (`/account/second-factor`): each step (the question before a change, the set-up, the recovery codes, the
  overview) takes the place of the one before, so the focus goes to its heading, and in the confirmation of an older session
  to the password or the code. The questions are part of the page, not dialogs of the browser. The QR code has a text
  alternative that points to the same secret as text, in groups of four, with a copy button. Copying says what was copied, never
  the secret itself.
- **Second factor asked for by the server** (ADR 0077): the page says why the visitor is there in the text above the button, and
  offers every other thing that works (a passkey, signing out, deleting the account). When the demand begins while another page is
  open, that page and what was typed into it stay; a message in the notifications says what to do and stays until it is closed, and
  its button opens the set-up in a new tab. The page says as text until when there is time. After that (ADR 0080) it has one heading that says
  the account is locked, what to do, and one button, to sign out; a login says it in the alert region of the page.
- **Passkeys** (`/account/passkeys`, the sign-in and the confirmation of a session): the prompt belongs to the browser and opens
  only when a button is pressed, never by itself. While it is open the button says "Waiting for your passkey" in a status text, and
  the other ways (the password, a recovery code, "Cancel") can still be used; they close the prompt and take the focus. Afterwards the focus is back on the
  button, and the alert region says what happened and what to do next. Where the browser has no passkeys a text stands in the place of the
  button. The buttons of the list name the passkey ("Remove Laptop").
- **Sign-in through a provider** (`/login`, `/login/oidc`): the button on the login page keeps the focus when something goes wrong, and a
  status text says that the page is on its way. The page people come back to is busy until there is an answer when this
  tab began the sign-in. Otherwise it says that none was started here and sends nothing before a press of its button. Loaded again while an
  account was being linked or a session confirmed, it says in the alert region what is not certain, with a link back. One alert region says
  how it ended and what to do next, and there is always a link back to the sign-in. The choice of a login name takes the focus to its
  heading, a refused name to the field, its end to the title; a button that goes away gives the focus to the title.
- **Linked account of a provider** (`/account/provider`): built like the pages with a list of the admin area below. The button names the
  provider ("Unlink https://…"). The confirmation at the provider leaves the page, which its text says before; afterwards a toast that stays
  says to start the change again. The toasts of this way go when the session ends. A tab that keeps nothing does not leave: the alert region says why.
- **Own sessions** (`/account/sessions`): built like the pages with a list of the admin area below. The button of an entry names the time of its login, the own
  one has no button and says "This session". "Sign out everywhere" stays on the page below every step, and its description says what it ends.
- **Own API tokens** (`/account/tokens`): built like the pages with a list of the admin area below. The buttons of a row name the token, the
  rights are words and not scopes, and what goes with a token is a table in the question.
- **Own data** (`/account/data`): two parts with a heading each; giving up leads the focus back to the heading of the part. While the copy is
  made the button says so, and the status region says when it is complete. The question before the deletion has its lists under
  headings, and the login name is typed: a wrong one gets the focus and an error at the field. What became of the account
  is a step with a heading that takes the focus, also when the answer was lost. An admin deletes a person with the same step.
- **Storage of the own sites** (`/account/usage`): the limits are a description list, the sites a table that becomes cards on a phone. Turning a page moves
  the focus to the heading of the list, which names the page. `/admin/usage` does the same, and the buttons of its rows name the account.
- **Reports about sites** (`/admin/reports`): the three lists are buttons that say which one is pressed; they keep the focus, and what is below them changes. A case and each question
  is a step with a heading that takes the focus, and the buttons of a row name the site. The words of a visitor have `dir="auto"`, keep their lines and are never a link. When a report
  came meanwhile, the alert region says so, the case is shown anew and the note stays.
- **Upload to a site** (`/account/upload`): a button each for files and for a folder does what dropping does. Each step (the choice, the upload under way, the version that waits, the
  end) has a heading that takes the focus. A status region says what is being done, once for each part and not for each percent, which the progress bar has; what went wrong is in the
  alert region, with the name of the file. "Cancel" is the only button while something is on its way, and the list of the sites is locked.
- **Upload without an account** (`/upload`): files or a text is a group of radio buttons, and files and folders have a button each, as on `/account/upload`. A site that was made or opened takes the place of the choice, and each
  of its steps has a heading that takes the focus. The key is text that can be selected, with a button that copies it, and stays above every step until somebody says that they have it. A status region says what is being done and an alert region
  what went wrong, with the name of the file. Leaving a site brings the focus to the title of the page.
- **Edit links of texts** (`/account/texts`, `/edit`): the first is built like the pages with a list, and the buttons of a row name the text. In the editor each file is a group with its number; a new one gets the
  focus in its name, and after one was removed the button that adds one has it. Nobody is sent away with unsaved words: a refusal is in the alert region, what was typed stays, and a field that is wrong has the error and the focus.
- **Admin area** (`/admin/...`): the question before a reset or before another issuer of the single sign-on is saved, the conflict with a change of somebody else and the way back to the
  form take each other's place, so the focus goes to the heading; a field the page or the server does not take gets the focus,
  and of a group of radio buttons the chosen one. "Saved" and the result of a preview are in the status region of the form while
  the focus stays on the button. The two versions of a conflict are a table with row headers, which becomes cards on a phone.
  On the pages with a list (people, invitations, service accounts, tokens) each step has a heading that takes the focus: the question,
  the link or secret, and the list afterwards. The buttons of a row name the entry they are about. When the entry or the whole
  list is gone, the focus goes to the heading instead of being lost. Copying a link or secret never says it aloud.
  The page of the zones works the same way: the form, the question with what changes, the sites in the way and a conflict are steps with
  a heading, and so are the kept names of a zone and the question before one is released (a former address of the server has one of its own).
  The page of the service accounts shows the sites that keep an account from being deleted in the same step. What public sites mean is the description of the switch, so a screen reader says it with the switch, and it stands
  again as text in the question before it is switched on.
  Turning a page of the list of people moves the focus to its heading, which names the page. The filters of the people and of the
  audit log are behind a button (`aria-expanded`), closed at first; a search closes them, the button then names them, the focus goes to
  the heading above the list, and the status region says how many were found. A field that is wrong keeps them open.
  The audit log can take several requests: a second status region says that it is searching and how much it has, one button in one
  place shows older entries, stops the search and goes on with it, so the focus stays on it; when the log ends, the button is gone
  and the focus goes to the heading. The fields for a time are the browser's own, with several stops for Tab in each.
- **Switched-off tools** (ADR 0038): when the answer about them arrives after the page, nothing moves: a tool that is open stays, the focus stays,
  and only the list and the search get shorter.

## Live regions

Both regions exist, empty, from the first render; text is put into them afterwards (a region that
arrives together with its text is not announced by every screen reader).

| Region                                | Role                                               | Used for                                                                                                                                                                                                                                                                                                                                     |
| ------------------------------------- | -------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Page announcer (kern `LiveAnnouncer`) | `status`, polite, atomic                           | "Navigated to ..." after each page change; "No connection" / "Connection is back" (`OnlineStatus`)                                                                                                                                                                                                                                           |
| Toasts                                | `status` (info, success, warn) and `alert` (error) | Short messages that need no action                                                                                                                                                                                                                                                                                                           |
| Search result count                   | `status`                                           | "3 tools found" / "No tools found" while typing                                                                                                                                                                                                                                                                                              |
| Tool results                          | `status` or `alert` (the tool's own)               | Done, failed, counts; the PDF tools announce every page action ("Moved 1 page to position 3.") and every undo and redo; a button that can be pressed twice in a row says where things stand after each press (the image editor: "Rotated right. Now turned 90° clockwise."), because some screen readers do not read an unchanged text again |
| Field errors                          | `alert` (kern's `Field`)                           | Announced once when the error appears. A tool that already says the same message in its own status region (when the visitor leaves the field) passes `announce={false}` to the field, so it is never heard twice (`tests/field-announce.test.ts`)                                                                                            |

## Motion

`prefers-reduced-motion: reduce` switches everything off: `theme.css` sets `animation: none`,
`transition: none` and `scroll-behavior: auto` globally, the mascots show their still pose
(ADR 0008), and the indeterminate progress bar stands still. `e2e/specs/motion.spec.ts` checks
this on every page, on the gallery (every component) and when the setting changes while the page is
open. There is no content that is only available through motion.

## Contrast, size and reflow

- Colours come from the design tokens; `tests/contrast.test.ts` checks the token pairs against
  4.5:1 (text) and 3:1 (UI parts) without a browser, and axe `color-contrast` checks the rendered
  result.
- The text can be enlarged: layouts use `rem`/`em` and wrap; the reflow test checks 320 CSS pixels.
- The page language is set (`<html lang>` follows the language switch); a phrase in the other
  language carries `lang`.

## Not automated

These are reviewed by hand on a UI change (and noted in the PR): the reading order with a screen
reader (NVDA/VoiceOver) on a new kind of widget, wording of names and error messages, 200 % text
zoom on a dense page, and keyboard use of anything built with canvas or WebAssembly output.
