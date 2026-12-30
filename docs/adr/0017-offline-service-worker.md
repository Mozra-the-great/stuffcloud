# ADR 0017: Offline service worker at `/sw.js`, covered by the privacy check

- Status: Accepted
- Date: 2026-11-27
- Decided in: issue [#190](https://github.com/Mozra-the-great/stuffcloud/issues/190) (T-25b, split from
  [#29](https://github.com/Mozra-the-great/stuffcloud/issues/29)), maintainer decision on the queue question SF19
  (option a, 2026-11-27)

## Context

SPEC 7 says "Tools may work offline once loaded (service-worker caching is optional)". A service worker can
only control the pages inside its scope, and the scope is at most the directory of the worker script's URL. The
app's build puts every file under `/assets/` with a content hash in its name; a worker there would cover
`/assets/` only. Two ways give it the whole origin: a fixed script at the root (`/sw.js`), or the script under
`/assets/` plus the response header `Service-Worker-Allowed: /` from every server that serves the app (Caddy,
`vite preview`, the static server of the Lighthouse gate).

The end-to-end privacy check (`web/apps/web/e2e/support/network.ts`, SPEC 14) fails a test when the page sends
anything but `GET`s of the page itself and of `/assets/<file>` without a query. A service worker breaks that
model in two ways:

1. The browser fetches the worker script, and the worker fetches the shell page into its cache and passes
   navigations on to the network. None of these is an `/assets/` file.
2. A worker's own requests are invisible to the check unless Playwright reports them. Chromium reports them
   (verified in the installed Playwright 1.65.1: on unless `PLAYWRIGHT_DISABLE_SERVICE_WORKER_NETWORK` is set; the
   experimental `PW_EXPERIMENTAL_SERVICE_WORKER_NETWORK_EVENTS` switch is not read there, and what older releases need is
   not verified). Firefox did not report them in an experiment with Playwright 1.65.1 (the server saw the worker's
   requests, `context.on('request')` did not; other releases are not verified). A check
   that cannot see the worker defeats its purpose, because the worker sits between the page and the network.

## Decision

1. **The worker is `/sw.js`, registered for the scope `/`.** It is a fixed, unhashed name at the root, emitted
   by a Vite plugin (`web/apps/web/scripts/service-worker.ts`) from `src/sw/sw.ts` as one classic script (the
   build fails if it imports a chunk). No `Service-Worker-Allowed` header anywhere.
2. **What it does.**
   - Install: fetch the shell into a new cache and only then `skipWaiting()`; if one file fails, the install
     fails and the old worker and its cache stay in charge. The shell is `/` (the index page, revalidated), every
     file `index.html` loads, the chunks of the app's own pages (`src/app/pages`: home, tools list, not found)
     and everything those import statically (CSS, fonts, logo, mascots, tool stickers).
   - Activate: delete the caches of older builds (own prefix `stuffcloud-` only, other caches are left alone),
     then `clients.claim()` (not waited for since the addendum of 2026-12-30).
   - Fetch: only same-origin `GET`s without a `Range` header. Navigations are network first, with the precached
     shell page as the fallback when the network fails (an answer of the server, an error included, is passed
     on as it is; the precached page is never replaced at runtime, so the cache stays one consistent build).
     `/assets/<file>` (one path segment of letters, digits, `.`, `_`, `-`, no query) is cache first; a miss is
     fetched and stored when it is a complete `200` of the own origin not marked `no-store` or `private`.
     `/api` and everything below it, `/sw.js` itself and every other request are never touched. Lookups ignore
     `Vary` (a module script sends an `Origin` header, and a server may vary on it; hashed files are the same
     bytes for everyone). This holds only while `/` is the static `index.html`: the shell page must never be
     personalised (no session data in it), or it must leave the precache.
   - Cache name: `stuffcloud-<build id>`, the build id being the first 16 hex digits of a SHA-256 over the name
     and content of every output file except the worker and the source maps. Every new build gets a new cache.
   - Tools are cached when they are used (their chunks, workers and assets), so the tool budgets bound the
     cache; nothing is fetched ahead for a tool the visitor never opened.
3. **Registration** happens after `load` (or at once if the page has loaded), in the production and end-to-end
   builds only (`import.meta.env.PROD`), never on the dev server, with `updateViaCache: 'none'`. A browser
   without service workers or one that refuses the registration keeps the app working online.
4. **Servers.** `/sw.js` is served `Cache-Control: no-cache` and never falls back to the index page (Caddy; the
   static server of the Lighthouse gate already serves every non-asset `no-cache`; `vite preview` sends
   `no-cache` for every file). The hashed assets stay `immutable`.
5. **CSP.** The worker needs `worker-src 'self'` (or `script-src 'self'`) and nothing else: an own file, no
   `blob:`, no `eval`, no `importScripts`. An end-to-end test registers it under a strict policy and fails on any
   violation. The app's own header set is decided in H-01 ([#45](https://github.com/Mozra-the-great/stuffcloud/issues/45)),
   including a CSP on the `/sw.js` response itself (the worker runs under that one, not the page's) and the
   `/sw.js` server rule of decision 4 for the production Caddy configuration.
6. **Privacy check.** The `path` rule gets three exemptions, each as narrow as the worker needs, and every
   other rule (origin, method, body, content of watched files, WebSocket) applies to these requests as to any:
   - `/sw.js` without a query, as a `script` (registration) or `other` (update check) request; a page `fetch`
     of it stays a violation;
   - `/` without a query, sent by the service worker (the precache of the shell page);
   - a request of the service worker for exactly the URL of a navigation the page made (the worker passes the
     navigation on; the page's own document request is recorded and checked as well).
   Each recorded request says whether the service worker sent it. The Playwright config sets
   `PW_EXPERIMENTAL_SERVICE_WORKER_NETWORK_EVENTS=1` (for releases that still need it) and refuses to run with
   `PLAYWRIGHT_DISABLE_SERVICE_WORKER_NETWORK`.
7. **Per-browser limit.** In Chromium the check sees every request of the worker, and a test proves it: a
   test-only worker (the real `/sw.js` with a listener appended) sends a watched file three ways and the check
   reports each of them, as sent by the worker. Firefox did not report a worker's own requests to Playwright 1.65.1;
   there the check sees the page's requests only, and the leak test is skipped with that reason. The worker is
   the same file in both browsers, so Chromium's run covers its behaviour.

## Consequences

- Positive: the shell, the pages and every tool a visitor has used work without a network; a new deployment
  replaces the cache in one step; nothing the worker does is unchecked in Chromium.
- Positive: no server needs a special header; the only server rule is "`/sw.js` is `no-cache`".
- Negative: a fixed path at the root is the one place where a new deployment must not leave an old file behind
  in an intermediate cache; `no-cache` and `updateViaCache: 'none'` handle that, and the browser checks the
  worker at least once a day anyway.
- Negative: the end-to-end tests now run with a worker in the page. A test that cuts the network or a chunk off
  (offline and error states) has to take the worker into account: the offline tests run against their own copy
  of the build on their own server and stop it (a real loss of the network in both browsers; Playwright's
  offline emulation does not reach a service worker in Firefox), and a test that aborts a chunk with
  `page.route` either runs before the worker is in charge or blocks the worker for that test, with the reason
  next to it.
- Negative: the precache costs a visitor about 0.6 MiB of storage and, after the first page load, about the
  same transfer as the first load again for what that load did not fetch (numbers in `docs/PERFORMANCE.md`).

## Open points

None.

## Removing the worker (runbook)

If a deployment ever has to take the worker back (a broken build reached the cache, or offline use is switched
off), deploy a `/sw.js` that installs at once, deletes every cache whose name starts with `stuffcloud-`, calls
`self.registration.unregister()` and has no `fetch` listener; every browser picks it up on its next update check
(at the latest on the next navigation, `no-cache` and `updateViaCache: 'none'`). Alternatively the app origin can send
`Clear-Site-Data: "storage"` once, which removes the worker and its caches together with the rest of the origin's
storage. Clearing the browser's HTTP cache alone does not remove Cache Storage.

## Alternatives considered

- **`/assets/sw.js` with `Service-Worker-Allowed: /`** (SF19 option b): no exemption in the privacy check for
  the script, but every server that serves the app (Caddy, `vite preview`, the Lighthouse server, any operator's
  own proxy) needs the header, and the worker would still fetch the shell page and pass navigations on, so the
  check needs the other two exemptions anyway.
- **No service worker** (SF19 option c): the app stays online-only; SPEC 7 allows it, but offline use of the
  tools is the cheapest way to show that they never need the server.
- **A library (Workbox)**: a dependency and generated code larger than the worker itself for three strategies;
  the plugin and the worker are about 200 lines with their own unit tests.
- **Caching navigations per URL**: every route is the same `index.html`, so one entry is enough; caching per URL
  would only grow the cache and mix pages of different builds.
- **Updating the cached shell page at runtime**: a newer page could name assets the cache of the running build
  does not have; the shell is replaced only together with its assets, by the next worker.

## Addendum (2026-12-04): the three exemptions confirmed, tightened, and Firefox covered

Maintainer decision on the queue question SF26 (option d, 2026-12-04), after SF19 a had named only `/sw.js` while
the implementation also exempts the shell fetch and the navigation pass-through. Both extra exemptions follow from
SF19 a: once the check sees the worker's own requests, it sees the precache of `/` and the pass-through of every
navigation, and neither carries data a tool can choose (a fixed `GET` of `/`; a repeat of a navigation the page was
allowed to make). Decision 6 stands with these changes to the check:

- The exemptions for `/` and for the navigation pass-through apply to the resource type `fetch` only (the type
  both browsers report for them); a worker request of another type for these URLs is a violation.
- A navigation covers one pass-through: the check counts the page's document requests per URL and every pass-through
  uses one up, so a second worker request for the same URL fails (was: a set of URLs the page had navigated to).
- Decision 7's Firefox limit is closed for the specs that run on their own server (`serveBuildCopy`, the offline spec):
  that server keeps a log of every request it receives, and the privacy rules apply to the log in both browsers
  (method, body, path, query, content, and the `Host` as the origin). It cannot name the sender, so it reads document
  requests and the worker script from `Sec-Fetch-Dest` and gives every other request the worker's exemptions;
  Playwright's record still checks the page's own requests in both browsers. Requests to another origin never reach the
  server and stay covered by Chromium's record only. The leak test with the test-only worker now runs in Firefox.
- Not decided here and tracked as #249: document requests of the page are exempt from the `path` and `query`
  rules (as before the worker existed).

Closed in #249 (SC-SW3): the exemption of a page's document requests was only ever meant for the page itself, which
may be any route of the app (an unknown path shows the not-found page, and the specs open one), and it predates the
worker. It no longer covers the query string. A document request of a page, in the browser record and in the server log,
has no query, with one exception: the app itself has one query string, the category filter `/tools?category=<id>` of the
tool list (`Tools.svelte`; the router sets it with `pushState`, so it is a request only on a reload or a deep link), where
`<id>` must be one of the closed list of tool categories (`TOOL_CATEGORIES`). A fixed word from a list of seven cannot
carry what a person put into a tool; a second parameter, another path or another value fails the `query` rule. The
worker's pass-through of a navigation to that address (resource type `fetch`, one per navigation) is allowed as well,
every other query on a worker request stays a violation. The path of a page stays free; `leaky-tool` shows the rule
failing with a disguised copy of a file in the address of a frame, which the `content` rule cannot recognise.

## Addendum (2026-12-30): the activation does not wait for `clients.claim()` (#381)

Decision 2 stands, but the worker no longer holds its activation until the claim is done: `activate` waits for the
old caches only, then calls `clients.claim()` and lets it finish on its own.

The reason is a fault seen in Firefox (Playwright 1.66.1). When a page of the app is just opening while the worker activates,
`claim()` sometimes does not settle. The worker then stays `activating`, and a browser holds back every navigation to the
origin until the worker is activated. So no page of the app opened any more, not in another tab either, while the page
that was open went on working. The longest a test waited was 29 seconds; whether Firefox ends this by itself later was not tried.
Measured in CI with a worker that reported each step to the server:

| Worker | Claims that did not settle | Of them, next page did not open | Visits |
|---|---|---|---|
| waits for the claim (as before) | 6 | 6 | 3559 |
| does not wait | 2 | 0 | 2701 |

Before that, 7 of 5100 visits with the shipped worker hung, all with the worker `activating` and no controller, and none of
1274 with service workers blocked. Three of the six in the table hung after `location.assign`, as after a click on a link, so
visitors could meet it too. Why Firefox does not settle the claim is not known.

What changes: a page may be uncontrolled for a moment after the worker is `activated`. Nothing in the app relies on the
order. When a claim does not settle, the page that was opening may stay without the worker until its next navigation.

## Links

- SPEC 7 (offline use), SPEC 14 (privacy check)
- Issue [#190](https://github.com/Mozra-the-great/stuffcloud/issues/190), [#29](https://github.com/Mozra-the-great/stuffcloud/issues/29)
  (budgets, PR [#189](https://github.com/Mozra-the-great/stuffcloud/pull/189))
- ADR 0004 (client-side tools), ADR 0007 (test strategy), ADR 0011 (routing, index fallback), ADR 0012 (tool
  registry and worker pool)
- `web/apps/web/src/sw/`, `web/apps/web/scripts/service-worker.ts`, `web/apps/web/e2e/specs/offline.spec.ts`,
  `web/apps/web/e2e/support/network.ts`, `docs/PERFORMANCE.md`
