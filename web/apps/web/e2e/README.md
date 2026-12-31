# End-to-end tests (Playwright)

Browser tests of the built app in Chromium and Firefox (issue #14, SPEC 14, ADR 0007). CI job:
`e2e` in `.github/workflows/ci.yml`, part of `needs` of `build`: parallel matrix legs, one for
Chromium and two for Firefox, which needs about half as long again (`e2e (chromium)`, `e2e (firefox-1)`,
`e2e (firefox-2)`, each `--project=<browser> --shard=<part>/<parts>`, a browser cache per browser and a report
artifact `playwright-report-<leg>`), so a leg stays well inside its timeout as tools are added.
`scripts/ci/test_e2e_legs.py` fails when a part of a browser is in no leg or a spec leaves a test out
(`test.skip`, `test.only`, a file that is not `*.spec.ts`).
The legs install no system packages: the runner image has the libraries, and `check-browser.ts` starts the browser
once before the build, so an image without one of them fails there with a message.

```sh
# once: the browsers (about 300 MB, cached by Playwright)
pnpm --filter @stuffcloud/web exec playwright install chromium firefox
pnpm e2e                    # from web/: build, start `vite preview`, run both browsers
pnpm --filter @stuffcloud/web e2e --project=chromium shell     # one browser, one spec file
pnpm --filter @stuffcloud/web exec playwright show-report         # after a CI-style run
```

## What runs against what

The tests run against `vite build` + `vite preview`, never the dev server, so minified chunks,
hashed assets and lazy routes are what is tested, under the headers a real instance sends. The build (`pnpm e2e:build`, output `dist-e2e/`)
is the production app with one difference: `e2e/vite.config.ts` swaps `src/app/tool-entries.ts` for
`e2e/app/tool-entries.ts`, which adds to the real tools (`src/tools/*`)

- the sample tool of the registry tests (`tests/fixtures/sample-tool`),
- `worker-lab`: hashes files in a pool of two workers, can start a job that never ends, downloads a report,
- `leaky-tool`: sends file content away five ways (POST, URL, beacon, worker, the address of a frame) on purpose, and calls the API
  like an account page would.

The test-only tools live in `e2e/app/tools/`, outside `src/tools`, so they are never part of the shipped
app (the source scan of `tests/tool-rules.test.ts` and the rule that generic components go to kern, #121, do not apply to them).
Their texts are in `e2e/app/messages.ts`.

## Hosted sites against the real Caddy

`e2e/serving/` is a suite of its own: it needs no build of the app but a Caddy and Python 3.11 (Linux, WSL).
`tests/serving/browser_stack.py` starts Caddy with `docker/caddy/serving.caddy`, made-up sites below `sites.localhost` and TLS, and
the specs try what a site must not be able to do: read or frame the app or another site, touch the cookie of the app, install a
service worker, run a script without an account, skip the warning page.

```sh
STUFFCLOUD_CADDY=/path/to/caddy pnpm --filter @stuffcloud/web e2e:serving
```

In CI it is a step of the job `dev-stack`, which has the image with Caddy; it runs in about 15 seconds. A new refusal gets a
counterpart that works in the same test (the app installs its service worker, a site loads its own picture), so that it
cannot pass because the browser refused for another reason.

## Rules for every spec

- Import `test` and `expect` from `../support/fixtures.ts`. Two things then happen on their own:
  - **Privacy** (SPEC 14): when the test ends it fails if the page sent anything except a `GET` of
    its own `/assets/...` (no query string), the page itself (any route, and no query string except the
    tool list's `/tools?category=<id>` with a known category and the login page's `/login?next=<account page>`), one of the three narrow exemptions of the
    offline service worker (`/sw.js`, the worker's `fetch` of `/`, the navigations it passes on, one per navigation; see "The offline
    service worker" below) or one of the page's two API reads, a `fetch` of `/api/v1/settings/appearance` (the season setting, SPEC 12) or of
    `/api/v1/settings/tools` (the tool switches, ADR 0038) without a query, or what `/privacy` and `/imprint` read (`/api/v1/settings/legal` and `/api/v1/features`,
    ADR 0044), or a call of an account page to the mocked API (see "Account pages
    and the mocked API" below), if anything went to another origin,
    if a WebSocket was opened, or if a piece of a file registered with `net.watch(buffer)` is in a URL,
    header or body (raw, hex, base64, base64url, percent-escaped). Workers are recorded too. The rules
    are in `support/network.ts` and tested without a browser in `tests/e2e-support.test.ts`.
  - **Uncaught errors** in the page fail the test.
  - **The policy of the app.** Page, assets and service worker come with the header set of `docs/security/hosting.md`, section 6.5
    (`scripts/app-headers.ts` reads it there), and a test fails when the Content-Security-Policy refused anything to its page (fixture
    `refused`; what happens inside a worker is not reported). A test that wants a refusal takes it out of the list. To add a style rule
    in a test, use `document.adoptedStyleSheets`: `page.addStyleTag` with a text is refused. A test that leaks on purpose takes the policy
    off one answer (`support/policy.ts`, or `serveBuildCopy({ withoutPolicy })`), never off all. `specs/policy.spec.ts` proves that the check can fail.
- `leaky-tool` proves the privacy check can fail (`specs/privacy.spec.ts`, "the check can fail").
- **Season setting.** The preview server has no API; the fixture answers `GET /api/v1/settings/appearance` for every
  page with `{"season": "off"}`, so no spec depends on the date it runs on. A spec that tests the season layer sets
  `test.use({ season: 'christmas' })` (any choice) or `'never-written'` (a `404`: the default `auto`, with
  `page.clock` fixing the day; `specs/season.spec.ts`).
  Those tests switch the enforcement off with `test.use({ enforcePrivacy: false })`; nothing else should.
- **Pages about the server.** The fixture answers what `/privacy` and `/imprint` read (`GET /api/v1/settings/legal` and `/api/v1/features`;
  only these two pages may ask): `test.use({ legal: { ... } })` sets the texts of the operator, `'no-answer'` fails the requests.
- **What stays in the browser.** After every test the names of all cookies, storage keys, caches and databases are compared with
  `src/legal/facts.json`, the list of the privacy page (ADR 0044). A new one fails until the page names it.
- **Tool switches.** The fixture answers `GET /api/v1/settings/tools` with a `404` (none is off); `test.use({ switchedOff: ['jwt'] })`
  switches tools off for a visitor (`specs/tool-switches.spec.ts`).
- Call `a11y.check(page, '<state>')` after each state a test puts on screen. It runs axe
  (`support/axe.ts`, rule sets in `support/axe-report.ts`: WCAG 2.0 to 2.2 A/AA and best practice) in
  the real browser and fails the test on any violation, whatever its impact, with a report of the
  rule, the element and the help link. Frames are scanned as well, those of another origin included; a frame that
  cannot be scanned fails the check. `specs/a11y.spec.ts` proves the gate can fail.
- A tool's spec also calls `expectKeyboardOnly(page, '<tool>')` (`support/keyboard.ts`): Tab visits
  every control in document order, nothing traps focus, every focused control shows a ring and is not
  covered. `pnpm new-tool` creates a spec with both. Rules and keyboard map: `docs/ACCESSIBILITY.md`.
- `specs/motion.spec.ts` runs with `prefers-reduced-motion: reduce` (the default of the config) and
  checks that nothing animates; the same pages with the setting off do.
- Wait for the first render (the `h1`) before you press a key or navigate: a navigation before the first
  render counts as the first load and does not move focus.
- No fixed sleeps: wait for something the user can see (`expect(...)`, `expect.poll`). No retries
  (`retries: 0`): a test that passes on the second try is a flaky test.
- Screenshots are attached to the report (`attachScreenshot`), never compared with a stored image.
- Files for uploads are generated (`support/files.ts`, deterministic noise), not committed. PDFs for
  the PDF tools come from `support/pdf.ts` (built with pdf-lib: page `n` is `100 + n` points wide, so
  the order of a saved file can be read from its page widths; `drawnPages` checks that a picture was
  really drawn). `pdf-compress` needs pictures, so its spec uses `tests/pdf-compress-fixtures.ts` (the scan of ADR 0022: a 300 dpi JPEG page with text and a photograph, the same bytes every run) and has the browser decode the picture of the saved copy and compare it with the original's. The measurement with a 100 MB PDF is not a test but a script: `node perf/pdf-large.ts` (`node perf/image-large.ts` for a 20-megapixel picture in the image editor, `node perf/image-memory.ts` for the memory of one and of two 50-megapixel edits).

## Account pages and the mocked API

The account pages (`/login`, `/login/oidc`, `/register`, `/password-reset`, `/account`, `/account/password`, `/account/second-factor`, `/account/passkeys`, `/account/provider`, `/account/tokens`) and the admin area (`/admin` and the pages below it) sign in,
sign out, register, change a password, manage the second factor and read the session, so they send what a tool never
may. A spec for them asks for the fixture `api` (`support/account-api.ts`): a mock of the API with one account
(`ALICE`) that checks the CSRF token of every write. `api.plan('POST /auth/login', problem(429, ...))` puts an answer in
front of the usual one, `'lost'` cuts the connection, `api.operations()` lists the calls. An operation the
mock does not know fails the test; add it there when a page needs it.

The mock also has a sign-up mode (`api.signup`), a mail switch (`api.mail`), a second factor, a password that a reset or a
change replaces, and one invitation and one reset link that work once. `specs/account-links.spec.ts` follows the secret of
such a link (ADR 0030): it runs against its own copy of the build and searches the address, the history, the storages, the
document, the caches, every request and the log of the server for it. A new kind of link gets a case there. The secret of an
authenticator app (`TOTP_SECRET`) and the recovery codes (`RECOVERY_CODES`), which the mock answers once each (#347), are
searched for in the same places, while the page shows them and after it was left. So is the password of the mail server
(`SMTP_PASSWORD`, #39): it may only be in the body of the write that stores it.

For the admin area the mock has a role (`api.role`), the settings groups (`api.setting(group)`; `api.write(group, value)` changes one
as somebody else would, with a new version) and the keys for secrets (`api.keys`, `api.smtpKey`). A write must name the version
it is based on, in exactly one way, or the mock throws; another version is answered with `412`, a dry run changes nothing, and
`signup`, `second-factor`, `smtp`, `oidc` and `provider-only` want a step-up (`api.fresh`). `api.providerUntil` restricts the own account to the provider (ADR 0081), `providerUntil` one of `api.people`. While `second-factor` asks one of an account without one
(`api.held`, ADR 0077), the mock answers everything but the set-up, signing out and the deletion with `403`. It also has pending invitations (`api.invitations`), service accounts
(`api.services`) and API tokens (`api.tokens`; `madeBy` names the token that made one, which goes with it, `maker` the other account whose rights it needs; those of `ALICE` are also the own tokens of `/account/tokens`), and one other person, `bob`. What an account uses is
`api.limitsUsed`, its limits `api.ownLimits`, the own sites are `api.ownSites`, the own texts with their edit links `api.texts` (`support/mock-texts.ts`), the reports about sites `api.reports` (`support/mock-reports.ts`) and the disk `api.disk`. The list of accounts is
`api.people`, on pages of `api.peoplePerPage`, with the rules of the last admin and of the own account. The audit log is
`api.audit`, newest first; an answer looks at `api.auditScan` rows, so a filter makes it short or empty. `api.managed` has the groups
that are managed as code.

**Passkeys** (#34, ADR 0031, `support/passkeys.ts`, `specs/account-passkeys.spec.ts`). In Chromium the browser's own WebAuthn answers, with
a virtual authenticator (`virtualAuthenticator`, over CDP); it insists on a domain name, so that test runs on `localhost` in place
of `127.0.0.1`. Firefox has no such thing: there, and for the ways an authenticator cannot be made to take, `stubPasskeys`
replaces `navigator.credentials`. `withoutPasskeys` takes WebAuthn or the secure connection away. What this proves: the options reach
the browser in a form Chromium accepts, its answer reaches the API with the right ceremony, challenge and origin, and the
pages handle every outcome. What it does not: the mock checks no signature, no counter and no flags (the tests of
`crates/passkey` and `crates/app` do), and no real device, phone or security key takes part.

Asking for `api` also switches on the one exemption of the privacy check (ADR 0028, `isAccountCall` in
`support/network.ts`). It covers a request only if **all** of this is true:

- it is a `fetch` of the page itself, not of the service worker; the archive of a site, which `/account/upload` sends, is an `XMLHttpRequest`;
- the address of the page at that moment is in `ACCOUNT_PAGES`, a closed list (a new account page is added there, a
  tool never is);
- it goes to the own origin, below `/api/v1/`, without a query string; an admin page may add exactly `?dry_run=true` to a write of a settings
  group, to encrypting the stored secrets again, to changing or deleting one account, or to changing, revoking or rotating one API token or revoking all of an account;
  `/account/tokens` may add it to the same writes of the own tokens, and `/account/data` to `DELETE /api/v1/account`;
  `/account/data` may add exactly `?files=true` to `POST /api/v1/account/export`;
  `/account` may add exactly `?end_edit_links=true` to `DELETE /api/v1/auth/sessions`;
  `/admin/users` may add `?revoke_tokens=true`, `?end_edit_links=true` or both, in this order, to `DELETE /api/v1/admin/users/<login>/sessions`;
  `/admin/users` may filter the list of accounts (`search`, `role`, `state`, `after`) and `/admin/audit` the audit log (`actor`, `action`,
  `kind`, `key`, `category`, `from`, `until`, `after`), each once, with a value of the right form, and nothing else;
  `/account/usage`, `/account/upload` and `/account/texts` may turn the list of the own sites and `/admin/usage` the one of the accounts (`after`);
  `/admin/reports` may pick a list of reports (`state`, `after`), filter the list of the blocked sites (`appealed=true`) and turn it (`after`), and
  filter the blocklist (`kind`: `sha256`, `path` or `text`) and turn it (`after`);
  `/admin/zones` may add exactly `?former_app=true` to the `DELETE` of one kept name.

Everything else stays a violation, on account pages too: another origin, another path, data in a query string, and a
piece of a file registered with `net.watch`. On every other page an API call fails the test even with `api` in use:
`specs/privacy.spec.ts` ("a tool that calls the API") proves it with `leaky-tool`, and
`tests/e2e-support.test.ts` checks each condition alone.

## Firefox, axe and the download link

On Linux, Firefox's content process crashed in axe (`frame.evaluate: Page crashed`, about every second run) after a
tool had produced a file, in `pdf-metadata` and `pdf-protect` (T-12). It was found with CI runs on a scratch branch
(Playwright traces, then axe one rule at a time, then ablation of the page and of the test):

- It is not the app and not memory: the same page state, scanned with the same rules, never crashed when the test had
  waited for the tool's status message (`The metadata is removed`, `Protected: ...`) before it touched the download link
  (0 crashes in more than 200 runs), and crashed in 11 to 12 of 25 runs when the first thing the test did after the click was
  `expect(page.getByRole('link', { name })).toBeVisible()`, which polls until the link appears.
- Terminating the workers, revoking the blob address, scrolling, the live region, the focus move, an `aria-labelledby` on
  the results section and the section element itself made no difference (each variant still crashed); the idle page never
  crashed either (12 s, 10 runs).
- Several rule sets crashed on their own in that state (the whole gate, `hidden-content`, `target-size`,
  `label-content-name-mismatch`); `color-contrast` alone and `document-title` alone did not in 10 runs each, so no single
  rule is to blame.

So: **after the click, wait for the status message, then look the link up**; the axe check stays, Firefox stays, there
are no retries. The status message is also what a screen-reader user perceives first. Not reproducible on Windows.

## Firefox, axe and a second page

`support/axe.ts` speaks axe's own protocol (`runPartial` in every frame, then `finishRun`) instead of using
`@axe-core/playwright`. That package opens a new blank page for `finishRun`, once per scan, and in Firefox on Linux the first
thing evaluated there, the whole source of axe, sometimes never returned: the test ran into its time limit, and the browser
did not close either. Measured on a CI runner (#381), two browsers at a time:

- a new page and axe's source evaluated in it at once: 31 hangs in 2207 rounds, always in that first evaluation. The page
  before and new pages still answered. In the 9 hangs whose processes were recorded, the main thread of a content process
  waited for a lock and used no CPU, so this is a deadlock in Firefox and not slowness. With trace recording on it did not
  happen in 1318 rounds, though the CI test that hung the same way recorded one: it depends on timing;
- a new page and only `1` evaluated in it: none in 4068; axe's source after a `goto('about:blank')`: none in 1576;
- this runner, which opens no page: none in 3640.

`finishRun` only merges results and needs no document, so it runs in Node. Compared at every `a11y.check` of the suite in both
browsers (1403 states), the violations and the incomplete results were the same as the package's. The passes differed in 47 states, in each of which the tool had finished something (a status text, a
preview) between the two scans.
So: **never evaluate a large script in a page that has not navigated yet**.

The extra page had a side effect: it reset where Firefox keeps the focus. Once Tab has left a page there, the last control of
the next page in the same tab can keep the focus for one Tab more. Three plain links show it, without the app. A second
`expectKeyboardOnly` after a navigation then reports a trap that is none, so give it a test of its own.

## Firefox and its memory of forms

Firefox remembers what a test submits in a form and suggests it when a later test of the same worker fills in the same text. A click shortly
after that reached the page without its `mousedown` in about one of 90 tries, so the button was not pressed (#381); with
`browser.formfill.enable` off (`playwright.config.ts`) it did not happen in 969. A spec that sets `launchOptions` itself replaces that setting.

## Firefox and colour profiles

Playwright's Firefox is built with colour management switched off (`gfx.color_management.mode` 0 in its `playwright.cfg`), so a picture with a
colour profile shows its stored numbers there. A real Firefox converts such pictures (mode 2, the same numbers as Chromium). A spec about colours
sets the preference in a file of its own (`specs/image-convert-colour.spec.ts`), because it belongs to the browser and not to a page.

## The offline service worker

The build registers `/sw.js` after `load` (ADR 0017), so every spec runs with a service worker that precaches the
shell and then takes over the page. What follows from it:

- **Privacy check.** The recorder also records the service worker's own requests (`serviceWorker: true`). The
  `path` rule lets through exactly three more things: `/sw.js` without a query as a `script` or `other` request (the
  browser registering and updating the worker), `/` without a query fetched by the worker (the precache of the shell
  page), and a worker request for exactly the URL a page navigated to (the worker passing the navigation on). The last
  two only for the resource type `fetch`, and the pass-through uses up one navigation: each navigation covers one
  request, a repeat is a violation (`Navigations` in `support/network.ts`). Everything else the worker sends is checked
  like any request; the rules are tested in `tests/e2e-support.test.ts`. The page's own document requests (a
  navigation, a frame) are checked for a query string as well: only `/tools?category=<id>` (`isAppAddress`) is allowed,
  and so is the worker's pass-through of that navigation. `leaky-tool` leaks a disguised copy of a file in the address of a
  frame to show that rule failing on its own (`specs/privacy.spec.ts`).
- **Per browser.** Chromium reports the worker's requests (verified in Playwright 1.65.1: on unless
  `PLAYWRIGHT_DISABLE_SERVICE_WORKER_NETWORK` is set, which the config refuses; the config also sets
  `PW_EXPERIMENTAL_SERVICE_WORKER_NETWORK_EVENTS=1`, which 1.65.1 does not read, and whether an older release needs it is
  not verified). Firefox did not report them to Playwright 1.65.1 in an experiment (the server saw them, the
  `request` event did not; other releases are not verified). The server's log closes that gap: `serveBuildCopy` keeps
  every request its server receives (`scripts/static-server.ts`, `onRequest`), the `serverLog` fixture option hands it to
  the recorder, and `specs/offline.spec.ts` sets it, so in both browsers every request that reached the server is checked
  against the same rules (`recordedFromServer`; method, body, path, query, content and the `Host` as origin). The server
  cannot tell the page from the worker; it reads document requests and the worker script from the browser-set
  `Sec-Fetch-Dest` header and treats every other request as one the worker may have sent, while Playwright's record
  checks the page's own requests in both browsers. What the server cannot see: requests to another origin (those are
  caught in Chromium's record only) and requests from specs that run on the shared preview server, which keeps no log
  (the worker is the same file there, and `offline.spec.ts` runs it in both browsers).
  `specs/offline.spec.ts` proves in both browsers that a test-only worker that leaks a watched file fails the check.
- **Offline and error states.** Playwright's routing (`page.route`) does not see a request the worker answers, and its
  offline emulation does not reach the worker in Firefox. `specs/offline.spec.ts` therefore runs against its own copy of
  the build on its own server (`serveBuildCopy` in `support/service-worker.ts`) and stops that server for a real loss of
  the network. A spec that aborts a chunk with `page.route` to show an error state blocks the worker for that test
  (`test.use({ serviceWorkers: 'block' })`) and says why next to it.
- **A navigation without a request in the trace.** While a worker controls or is taking over the origin, Firefox asks it first, and
  Playwright reports the request only after the worker has answered. A navigation that waits for the worker therefore looks as if
  the browser had never started it. That was how the hanging `clients.claim()` showed (#381, ADR 0017 addendum): look at
  `navigator.serviceWorker.getRegistrations()` before anything else.
- `waitForServiceWorker(page)` waits until the page is controlled by the active worker.

## Two checkouts on one machine

The preview server listens on port 4173 and a local run reuses a server that is already there, which may be the
build of another checkout. Set `E2E_PORT` (1024 to 65535) to give a run its own port.

## A machine that injects traffic

Security software that injects scripts into the browser (seen with a local antivirus in Firefox) makes
the privacy check fail on requests the app did not send. `E2E_IGNORE_HOSTS=host.example,other.example`
leaves requests to those hosts (and their subdomains) out of the record. Never set it in CI.
