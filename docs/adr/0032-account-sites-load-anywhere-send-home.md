# ADR 0032: Account sites load from anywhere and send only to themselves; no service workers on sites

- Status: Accepted
- Date: 2026-12-23
- Decided in: owner question SF41 (option a, 2026-12-23: decision D1 of
  [`docs/security/hosting.md`](../security/hosting.md)), issue
  [#45](https://github.com/Mozra-the-great/stuffcloud/issues/45) (H-01), PR
  [#377](https://github.com/Mozra-the-great/stuffcloud/pull/377)
- Supersedes: nothing. It fills the open point "exact CSP" of
  [ADR 0002](0002-static-hosting-and-origin-isolation.md) for sites with JavaScript.

## Context

Sites of accounts may run JavaScript (SPEC 6). They may share a registrable domain with the app and with other services of
the operator ([ADR 0009](0009-zone-model-and-shared-domain-isolation.md)). To a browser such a site is *same-site* with
them, so `SameSite` cookies go along with its requests. The app defends itself with `Origin` checks and CSRF tokens. Other
services on the domain may not.

A Content-Security-Policy cannot protect visitors from the author of a page. It can decide what the page may load and where
it may send. Whatever is allowed at the start stays: closing it later breaks sites that people have published, opening it
later breaks nothing. That makes this expensive to reverse in one direction.

A service worker runs on the site's origin, answers navigations itself and stays in the visitor's browser. A test in
Chromium and Firefox showed that a page made by a worker carries none of the headers the server sends.

## Decision

1. **Load from anywhere, send only home.** Account sites may load scripts, styles, pictures, fonts, media and frames from any
   HTTPS source; inline scripts and `eval` are allowed. `connect-src` allows only the own origin (plus the local `data:` and
   `blob:`), `form-action` only the own origin.
2. **No service workers on any site.** A request that carries `Service-Worker: script` gets `403` on every site address, on
   both listeners. Normal workers (own files and `blob:`) work.
3. **The policy goes on every response of a site,** scripts and pictures included, because a worker runs under the policy of
   its own script response.
4. The exact strings are in [`docs/security/hosting.md`](../security/hosting.md), section 6.2, and are changed there together
   with code and tests. A change that opens decision 1 or 2 needs a new ADR.

The app keeps its own service worker ([ADR 0017](0017-offline-service-worker.md)); this record is about hosted sites only.

## Consequences

- Positive: a hosted site cannot send a cross-origin `fetch`, beacon, WebSocket message or form to the app, to another service
  on the domain or to the LAN. This is a second layer for the app and often the only one for other services.
- Positive: every answer of a site comes from the server, so headers, interstitial, takedown and expiry work on the next
  request.
- Positive: exports of common site generators, CDN scripts, web fonts and embedded maps work unchanged.
- Negative: external APIs, form services, analytics that send data, comment widgets and login popups do not work on sites.
  Sites have no offline mode.
- Negative: this is no protection against a hostile author. A script can still leak data through a link, a picture address or
  a navigation, and a frame of a foreign page follows its own rules (accepted risk, `hosting.md` 4.3).
- Negative: `403` depends on a header that browsers set. A browser that did not send it could register a worker; the service
  worker specification requires it.

**How it is tested** ([#47](https://github.com/Mozra-the-great/stuffcloud/issues/47), H-03): the tests read the header set from
`hosting.md` and compare it with every kind of response on both listeners. Browser tests in Chromium and Firefox publish an
account site and show that `fetch`, beacon and a form to another origin do not arrive, neither from the page nor from a
worker; that inline scripts, modules, WebAssembly and workers run; and that `serviceWorker.register()` fails. The review
([#61](https://github.com/Mozra-the-great/stuffcloud/issues/61), H-17) repeats it from a same-site site against the app.

## Open points

None. A switch per site for external APIs was not asked for; it would need a new ADR.

## Alternatives considered

- **Fully open** (`connect-src https:`): external APIs would work, but every site could send requests with the visitor's
  same-site cookies to the app and to other services on the domain.
- **Own files only** for everything: little more protection, because the author controls the scripts anyway, and it breaks web
  fonts, CDN scripts and embeds.
- **Allow service workers, limited by `worker-src`:** the directive cannot tell a service worker from a normal worker, so this
  would forbid both or neither.
- **Allow service workers and clean up at a takedown** (`Clear-Site-Data`): a worker answers without asking the server, so the
  cleanup may never arrive.

## Links

- [SPEC 5.5](../SPEC.md#55-isolation-when-the-app-shares-a-domain-with-sites), [8.5](../SPEC.md#85-sandbox-and-isolation-static-only)
- [`docs/security/hosting.md`](../security/hosting.md) (threats HT-01, HT-02, HT-05, ZT-01, ZT-08)
- [Service Workers specification, script request](https://w3c.github.io/ServiceWorker/#service-worker-script-request)
