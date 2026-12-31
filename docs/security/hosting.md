# Hosting: threat model and header policy

Status: **approved** by the owner on 2026-12-23 (sections 9 and 10).
Issue: [#45](https://github.com/Mozra-the-great/stuffcloud/issues/45) (H-01).
Basis: [SPEC](../SPEC.md) 4, 5, 8, 11; ADR [0002](../adr/0002-static-hosting-and-origin-isolation.md),
[0006](../adr/0006-edge-and-core.md), [0009](../adr/0009-zone-model-and-shared-domain-isolation.md),
[0017](../adr/0017-offline-service-worker.md),
[0032](../adr/0032-account-sites-load-anywhere-send-home.md).

This document sets the rules that the hosting issues build and test. The header sets and the content types are data in `crates/core/src`
(`headers.rs`, `content_type.rs`); Caddy's configuration is generated from them ([ADR 0049](../adr/0049-how-caddy-learns-which-sites-exist.md)), and
`tests/serving` checks a real Caddy against the tables below, and `web/apps/web/e2e/serving` what Chromium and Firefox make of it.
Short on time? Read sections 4.3 (accepted risks), 6 (headers) and 9 (decisions).

Names used in examples: app `https://stuff.example.org`, sites `https://<name>.example.org`, another service of the
operator `https://auth.example.org`. App and sites share a domain here on purpose: it is the harder case.

## 1. Assets and actors

| Asset | Why it matters |
|---|---|
| App sessions, accounts, admin functions | Full control of the instance |
| Database, site files, secrets key | Everything that is stored |
| Internal sites, and the fact that they exist | The operator's private content and names |
| Site passwords and burn-after-reading texts | Content somebody meant to protect |
| Visitors: their browser, passwords, cookies | They trust the domain |
| Other services on the same zone | They did not ask to share a domain with strangers' scripts |
| Reputation of the domain | One phishing site can get the whole domain blocked |

| Actor | Can do | Trust |
|---|---|---|
| Internet visitor | Any request to the tunnel listener | None |
| LAN client, not signed in | Any request to the LAN listener; anonymous (internal) sites where a zone allows them, each changed only with its key (ADR 0083) | None |
| Account holder | Publishes sites with JavaScript, public ones where the zone allows it | Low: an account may be stolen or hostile |
| Moderator, admin | Takedown; zones and settings | High |
| Operator | DNS, tunnel, certificates, deployment | Full |
| Tunnel provider | Ends TLS for public sites: sees and can change that traffic | Accepted by the operator who uses a tunnel |

## 2. Data flow and trust boundaries

```mermaid
flowchart LR
  I[Internet visitor] -->|B1| P[Tunnel provider]
  P --> C[Tunnel connector]
  C -->|B2| T[Caddy: tunnel listener]
  L[LAN client] -->|B3| N[Caddy: LAN listener]
  T -->|public sites| F[(Site files, read-only)]
  N -->|all enabled sites| F
  T -->|"B4: /.stuffcloud/ routes, forward_auth"| E[edge]
  N -->|B4| E
  N -->|"B5: app address only"| A[app]
  E -->|"B6: reads"| D[(File for edge)]
  A -->|writes| D
  A --> S[(SQLite)]
  A -->|"B7: unpack, publish"| F
```

| Boundary | Rule |
|---|---|
| B1, B2 | Everything is hostile. Only public sites and their `edge` routes answer. The app address is not configured here. B2 is TLS and the connector checks the certificate (ZT-12). |
| B3 | Hostile too: the LAN holds phones, guests and browsers that run foreign pages. |
| B4 | `edge` treats every header and body as hostile. It learns the listener from **the port Caddy connects to** (one port per listener), never from a header. |
| B5 | Only the LAN listener has this route. |
| B6 | `edge` reads one small file that `app` replaces as a whole: sites with a password, hashes, the keys of the cookie ([ADR 0060](../adr/0060-the-edge-process-and-its-file.md)). Attempts are counted in memory. That a text was read is an empty file in a directory of its own, of which `app` looks only for names that it knows ([ADR 0074](../adr/0074-a-text-that-can-be-read-once.md)). Reports about sites are files in another one, never more than there is place for, and `app` reads them as hostile ([ADR 0082](../adr/0082-reports-about-sites.md)). |
| B7 | Uploaded names pass `SafeRelPath`; Caddy mounts the files read-only. |
| Browser: site to app | Not a domain boundary (ADR 0009). `__Host-` cookies, the `Origin` check and the CSRF token carry it. |

## 3. STRIDE overview

`HT` threats concern the engine, `ZT` threats the zone model. Details are in section 4.

| | Caddy listeners | `edge` | `app` (upload, publish) | Browser of the visitor |
|---|---|---|---|---|
| **S**poofing | ZT-04, ZT-05 | HT-09 | covered by ADR 0005 | HT-05, ZT-03 |
| **T**ampering | HT-03 | HT-10 | HT-07, HT-08 | HT-01, HT-02, ZT-02 |
| **R**epudiation | HT-12 | HT-12 | HT-12 | none |
| **I**nformation disclosure | ZT-06, ZT-07, ZT-09 | HT-09, HT-10 | HT-07 | HT-04, ZT-08 |
| **D**enial of service | HT-06 | HT-06 | HT-06, HT-08 | ZT-02 |
| **E**levation of privilege | ZT-05 | HT-11 | HT-07 | HT-01, HT-02, ZT-01 |

## 4. Threats

### 4.1 Hosting engine

| ID | Scenario | Decision or mitigation | Issue | Proof |
|---|---|---|---|---|
| HT-01 Stored XSS across origins | A site's script tries to read the app, another site or a session. | Each site is its own origin. User HTML never renders on the app origin. No response of the app or of a site carries a CORS header. Anonymous sites get no scripts (section 6.1). Previews are sandboxed frames of the site origin (section 6.5). | #47, #51, #54 | XSS payload suite on both classes; test page on a site that tries to `fetch` and frame the app |
| HT-02 Header bypass by service worker | A site's service worker answers navigations itself. Its pages carry none of our headers, and it survives a takedown in the browsers that have it. | Service workers are refused on every site (ADR 0032): a request with `Service-Worker: script` gets `403`. The browser always sends that header for the worker script ([spec](https://w3c.github.io/ServiceWorker/#service-worker-script-request)). | #47 | Browser test: `register()` fails on an account site, dedicated workers still run |
| HT-03 MIME confusion | A file is served as one type and run as another, for example a script inside a "picture". | The type comes from the table in section 7, never from the uploader or from sniffing. Every response has a `Content-Type` and `nosniff`. Unknown types are downloads. | #47, #52 | Table-driven test for every row, plus polyglot files |
| HT-04 Leak of an unguessable name | A site links to another page, which sees the address of the unlisted site. | `Referrer-Policy: no-referrer`, wildcard certificates (no site name in certificate logs), `noindex`. | #46, #47 | Header test; certificate names checked in the test-CA run |
| HT-05 Phishing | A public site imitates a login page on the operator's domain. | Interstitial (section 6.4), `form-action 'self'` and `connect-src 'self'` (no easy way to post the catch elsewhere), report path and takedown ([ADR 0082](../adr/0082-reports-about-sites.md)): a blocked site stays offline, and when it is deleted nobody gets its name for 90 days, also when it is deleted while a report waits. The same files are not published again under another name ([ADR 0084](../adr/0084-moderation-and-blocklist.md)), files that were changed are; name rules without Punycode. This slows phishing down; it does not stop it. | #47, #55 | Browser tests of interstitial and blocked posts; takedown test |
| HT-06 Resource exhaustion | Huge uploads, many small files, slow requests, password guessing that burns CPU, report floods. | Quotas counted while streaming, a **file-count limit** (D8), rate limits per address (memory only) and per account, body and time limits in Caddy and `edge`, a cap on parallel Argon2id checks in `edge`, one for each site, and a pace for each line over all sites. `edge` checks the head of a form before it reads the body, which needs one of a few places of its own, so the question of `forward_auth` always has some. Every file and directory counts 4 096 bytes on top of its content, some of the disk always stays free, reports have paces for each line, network and site and a largest number of files, and changes of sites and files have a pace for each account, which counts directories and what comes out of archives, also of those that fail (#544), while edit links have paces apart from the account (ADR 0069), but nobody waits to take a site offline or to delete it (#503). Clients without an account have paces for each line and network, a part of the places, and one limit for the number and the bytes of all their sites, which takes nothing from accounts (ADR 0083). An upload reserves its size before its first byte, runs in one of a few places and ends when it is too slow; other requests that use the store have a few places too, which they keep until the store is done, so they cannot take the threads of the database, and lists of files come in pages (ADR 0057). A copy of an account with its files runs in one of 16 places, 1 for each account, ends when it is too slow and with its session, and shares 128 MiB of memory with the others (ADR 0058). On-demand TLS stays off, so a made-up name never causes a certificate order. | #46, #50, #104 | Limit tests at and one past each limit; flood tests; `edge` answers a public site's report while password checks are saturated |
| HT-07 Zip-slip, links, devices | An archive entry escapes the site directory or points to a file of the host. | Every entry passes `SafeRelPath`. Links, devices, duplicates and names that differ only in case are refused, and the whole archive with them (ADR 0065). It is read in one way only: wherever another program looks for its end, there is only the end that was read, so it sees the same files. Caddy follows symlinks ([docs](https://caddyserver.com/docs/caddyfile/directives/file_server)), so the storage never creates one, publishing refuses a tree that holds one, and nobody but `app` can write there. | #48, #52 | Crafted archive corpus and fuzz target, which reads as other programs do; a comparison with Python (`tests/serving`); a tree with a planted link is not published (Caddy itself would follow it: `tests/serving`) |
| HT-08 Archive bombs, half-published sites | Extraction fills the disk, or a crash leaves half a site online. | Limits apply while extracting, to what really comes out: at most 100 times the archive after the first 16 MB (the admin can set 20 to 1000; the limits of a site and an account count at every ratio), with a limit for blocks that give nothing and only cost time, and no number of the archive is believed. Nested archives are not unpacked. An archive becomes a whole draft or none, and a crash leaves none (ADR 0065). Only the state `published` has a route, so a draft is not served whatever lies in the store. | #48, #49, #52 | Bomb fixtures; crash at every step of a publish and a deletion, then a restart |
| HT-09 Password bypass or guessing | A visitor reads files without the password, replays a cookie on another site, or guesses. | `forward_auth` covers **every** path of the site, assets included, and fails closed when `edge` is down. The cookie is `__Host-`, signed, short-lived and bound to site id **and password version**, so a new password ends old access. Attempts are slowed, never locked for good (a lock would let anybody shut the owner's visitors out): for each client, for each line (an IPv4 address or a /56 of IPv6), for each network (a /24 or a /48) and for each site. Half of the pace of a site is a reserve for networks with fewer than three wrong passwords there in six hours, so neither a line nor one or a few networks can keep others out. **Left:** ten networks can make new visitors try again for about half a minute in six hours, and some 7,200 (a provider with a /32, a large botnet) can keep them out; who is in stays in, and neighbours of an attacker share its part. A client waits for 10 minutes at most, so everybody behind one address can be kept waiting by one of them; one address still has about 1,100 guesses a day for a site, and a /56 about 2,400 (ADR 0073). A client that Caddy cannot name has only the pace of the site (ADR 0060). The name of the site is refused as its password. `app` tells `edge` before it changes a route, so a step that fails closes the site and opens none; until the answer says "done", the old state may still be served (ADR 0063). | #53, #104 | `limits_tests.rs` and `test_edge.py`: one network, and ten, against visitors with the right password. `protected_sites_tests.rs`: a failure and a crash at every step. `test_site_passwords.py`, with the real `app`, `edge` and Caddy. Every path without a cookie; cookie of site A on site B; old cookie after a password change; `edge` stopped |
| HT-10 Burn race and accidental burn | Two people open the link at once; a link preview consumes the text. | Only a `POST` from the page that asks consumes, with the origin of the site. `GET` and `HEAD` never do. `edge` makes an empty file for the text that can exist only once, and it is on the disk before the text is sent: a broken connection loses the text, it never shows it twice. Caddy opens no file of such a text by its path, only the page that `edge` names. After an older database was put back nobody gets the unread texts until the operator says what they are ([ADR 0074](../adr/0074-a-text-that-can-be-read-once.md)). `no-store`. **Left:** a program that sends forms on its own; database and directories put back together, until the operator says so ([EDGE.md](../EDGE.md)). | #53, #104 | Sixteen parallel `POST`s give one success; bot-like `GET`s change nothing; a failure and a crash at every step of `app` (`crates/app/src/text_reads_tests.rs`), a stopped `app` and a restore (`tests/serving/test_texts_once.py`) |
| HT-11 `edge` is taken over | A parser bug gives an attacker the only process that faces the internet. | Small binary without upload, account or admin code; own fuzz targets; distroless, non-root, read-only file system; a network with Caddy alone and without a way out. **SQLite has no rights per table**, so `edge` does not get the database: `app` writes a small file for it, mounted read-only (ADR 0060); the only places that it can write to are the directory of the marks of read texts, of which `app` believes nothing but names that it knows, and that of the reports, which `app` reads as the words of a stranger, and `edge` runs as another user than `app`. What an attacker still gets are the names of the sites with a password, internal ones included, their hashes, and the keys of the cookie, until they are replaced (`site replace-keys`). It can also use up texts that can be read once, and let one be read again by deleting its mark before `app` has seen it; it does not get their content, only the names of their directories, which lead a visitor nowhere. It has one place to write to now: it can fill that disk, close the directory to `app` so that texts that were read keep their content (`stuffcloud_read_once_marks_unread`), and give a mark a wrong time (ADR 0074). Reviews follow [edge-review.md](edge-review.md). | #104 | `scripts/ci/check_edge_dependencies.py`; `test_dev_stack_proxy.py` (the network); container gate; `the_file_holds_these_columns_and_no_others` |
| HT-12 No trace of abuse | Nobody can say who published or removed a site. | Audit log for publish, visibility change, takedown, block, a change of it, its end, an appeal, an answer to a report, a ban, the blocklist, a publish that it refused and zone change: internal ids only, no addresses. A publish that the app finishes after a restart has the account and session or token that asked for it. Anonymous sites leave no identity; that is wanted. The log has `anonymous` for making one and `site:<id>/key` for what its key does (ADR 0083). | #49, #55 | One audit row per action, without address or token |
| HT-13 Malware and illegal content | A site is used to hand out files. | Program files are refused from anonymous users and only downloadable from accounts (D4). A moderator blocks a reported site, and deleting it does not free its name (ADR 0082). Its files go on a blocklist of hashes, and moderators add paths and texts: every version is compared with it before it goes online, whatever way it came (ADR 0084). A changed byte is another hash, and archives inside a site are not opened. | #52, #55 | Table test; blocked hash stays blocked under a new name |
| HT-14 Encrypted one-time texts (#111) | Content the server cannot read cannot be moderated or matched by the blocklist. | Text only, a few KB, short expiry, one view, rate limits, no attachments. Anonymous links work on the LAN only. | #111 | Limit tests; anonymous client cannot get a public link |
| HT-15 Taken-down content stays online | A cache at the tunnel provider or in a browser keeps serving it. | `Cache-Control: private, no-cache` on all site content (D6). | #47, #49 | Header test; expired and taken-down sites answer like unknown names on the next request |
| HT-16 Name takeover | A site is deleted, somebody else claims the name and inherits its links, bookmarks and the visitors' local storage. The same happens to a zone whose DNS still points here. | A chosen name stays reserved for its last owner for 90 days (D5) when its site was published for a day or longer ([ADR 0055](../adr/0055-only-names-that-were-in-use-are-held.md)), and a former address of the app for everybody. The name of a site that was blocked, or that a report was waiting about, is held for nobody, whatever its age ([ADR 0082](../adr/0082-reports-about-sites.md)). Nobody gets a name before the files of its last site are gone ([ADR 0056](../adr/0056-the-life-of-a-site.md)). Sites and held names of an account are limited together, and an account that comes and goes leaves no hold unless its sites were online for a day or were reported; an admin sees the held names and can release one (audited). **Accepted:** with open sign-up, accounts that do publish for a day and leave can block up to the limit of names each. Random names have 50 bits, so one practically never comes back. A disabled or unknown zone serves nothing. Operator docs: remove DNS records before giving up a zone. | #46, #49 | Claim by another account inside and after the hold; a cycle of accounts that take names and go; request for a disabled zone |

### 4.2 Zone model

| ID | Scenario | Decision or mitigation | Issue | Proof |
|---|---|---|---|---|
| ZT-01 Same-site CSRF | A script on `x.example.org` sends requests to the app. The browser counts this as same-site, so `SameSite=Lax` cookies go along. | The app demands its exact `Origin`, `Sec-Fetch-Site: same-origin` when present, and a CSRF token (exists, `core::csrf`). On top, `connect-src` and `form-action` keep a site from sending cross-origin `POST`s at all (D1). | done in #32; #47, #61 | Existing tests; browser test from a same-site site against every write route |
| ZT-02 Cookie tossing and bombing | A site sets cookies for `.example.org`: fake sessions, or so many that requests to the app fail. | Tossing has no effect: the app reads only its own `__Host-` names, `edge` too. **Bombing is accepted** (SPEC 5.5): denial of service for that visitor until the cookies are cleared. | done in #32; #104, #61 | Tossed cookies ignored by `app` and `edge`; bombing leads to an error, never to a wrong session |
| ZT-03 Credentials offered to the wrong host | (a) Password managers often match on the registrable domain ([example](https://bitwarden.com/help/uri-match-detection/)) and offer the app's password on a hosted site. (b) If the app sits at the apex `example.org`, a site on `x.example.org` may ask for passkeys of `example.org` ([WebAuthn 13.4.8](https://www.w3.org/TR/webauthn-3/#sctn-code-injection)). | (a) **Accepted**, with advice to operators: a zone of its own for sites of strangers. (b) The app accepts only its exact origin, never a subdomain, and refuses framed ceremonies; `Permissions-Policy` switches passkeys off on sites. That header is not supported everywhere, so the origin check is the real defence. Prefer `stuff.example.org` over the apex. | #34, #47 | Assertion made on a sibling host is refused; header test |
| ZT-04 Forged forwarding headers | A client sends `Host`, `X-Forwarded-*`, `Forwarded` or tunnel headers to pass as LAN, internet or another client. | LAN or internet is decided by the listener only. The client address, used for rate limits alone, is taken from forwarding headers only when the peer is the configured tunnel connector or proxy. Caddy drops these headers from everyone else. | #47, #104 | Listener tests of SPEC 14 on both listeners and on `edge` |
| ZT-05 App reachable from the internet | Wrong DNS or tunnel rules route the app address to the tunnel. | The tunnel listener does not know the app address, so it answers like an unknown name. DNS rebinding to the LAN listener fails too: a foreign `Host` is an unknown name. | #47, #60 | App address and foreign `Host` on both listeners |
| ZT-06 Tunnel as an oracle | Somebody probes which internal names exist. | Internal site, app address, expired site, disabled zone, site without files and unknown name get one answer: same status, headers and body, on every path and method, without a database-dependent delay. | #47, #104 | Byte-for-byte comparison; `edge` routes included |
| ZT-07 Internal names leak in public data | Public DNS records, certificate logs, or **our own headers**: `frame-ancestors` for the preview names the app address. | On the tunnel listener `frame-ancestors` is `'self'` only (section 6). Platform pages never print the app address there. A public certificate for the app address appears in certificate logs; the name is not a secret, reachability is what counts. Docs: no public record for the app address. | #46, #47, #60 | No response of the tunnel listener contains the app host; DNS check in #61 |
| ZT-08 Cookies of other services | `auth.example.org` sets a cookie for `.example.org`. Every site there receives it; scripts can read it unless it is `HttpOnly`. A sub-level does not help. Other services may also rely on `SameSite` and lack an `Origin` check. | stuffcloud cannot repair this. Admin > Zones shows the advice: trusted accounts only, no anonymous hosting, reserve the service names. D1 closes the easy way to attack such services with `POST`s. Caddy and `edge` never log cookies. | #46, #47 | Text present in UI and docs; log test |
| ZT-09 Visibility change | public to internal: the site stays reachable or cached. internal to public: something private goes online. | To internal: takes effect with the next request, without restart. The database changes first, then `app` renames the route file, or removes it when that fails, so the site is offline and not public. When it can do neither, the site may stay public: the request answers `503` `still-served`, `/readyz` answers `503`, and `app` tries again until the file is gone. The same while another process holds the lock of the routes: files are only taken away then, and nothing is promised ([ADR 0050](../adr/0050-routes-follow-the-database.md)). To public: `may_host` is checked again, and UI, API and CLI need an explicit value, never a default. | #46, #47, #58 | Switch in both directions under load; a failed rename takes the site offline; a file that cannot be removed gives `503` `still-served` and an instance that is not ready, and is tried again |
| ZT-10 Anonymous content on the internet | An anonymous client gets a public site by a detour (create, switch, API, CLI). | Owner answer SF10: **anonymous content is never public**, in any zone. Internet-reachable content always has an account behind it. One function decides (`core::hosting::may_host`). A site without an account has routes of its own without any field or path for a visibility, and its key opens no other (ADR 0083). As a second lock, publishing to the tunnel listener refuses a site without an owner. | #47, #54, #61 | Policy matrix; a database row forced to "public, no owner" is not served; every other route with the key of such a site answers 401 (`anonymous_sites.rs`) |
| ZT-11 A site named like another host | A site takes a name of the app, of a service, or of a nested zone. | Section 5. | #46 | One test per layer |
| ZT-12 A third party between connector and Caddy | Another container in their network reads the requests of visitors, with the password or the cookie of a protected site, or answers in the place of Caddy. | The tunnel listener speaks TLS 1.3 only, whatever name is asked for. Its certificate comes from an authority that Caddy keeps for this alone; the connector trusts it, gets its root certificate and no key, and never skips the check ([ADR 0051](../adr/0051-tls-to-the-tunnel-listener.md)). Who may connect at all is a matter of the network: the listener answers public sites only. | #47 | Plain HTTP, another authority, another name and, for every name, an older TLS version are refused; a renewal and a new start keep the root |

### 4.3 Accepted residual risks

The owner accepted these on 2026-12-23 (D10).

1. A site with scripts can attack **its own visitors**: phishing, mining, tracking. We slow it down and remove it fast.
2. Cookie bombing against the app on a shared domain (ZT-02).
3. Password managers may offer credentials across subdomains (ZT-03).
4. Domain-wide cookies of other services reach hosted sites (ZT-08).
5. A script can still leak what it knows through a link, a picture address or a navigation. CSP cannot prevent that.
6. The tunnel provider sees public traffic in clear text.
7. A burnt text is lost when the connection breaks at the wrong moment (HT-10). Its content is off the disk about two minutes later, not at once, and what a disk, a snapshot or a backup keeps is beyond the app (ADR 0074).
8. A site's script shares the origin with `/.stuffcloud/report` and could read or send a report there. The form therefore
   asks for no personal data, and reports about a site are hints, not proof: a site can report itself, or use up its own pace of reports, and only a person decides.
   `edge` takes a report only from a navigation that the visitor sees (`Sec-Fetch-Mode: navigate`, `Sec-Fetch-Dest: document`), so no `fetch` and no hidden frame uses up the
   paces of a visitor. What remains: a script can send the form by leaving its own page or, after a click, in a new window. Browsers that do not send these headers can still be used
   in silence: old ones, and every browser on a site without HTTPS. A site can also cover up what its visitors would report, and never link to the page.
9. Anonymous pages may redirect with `<meta http-equiv="refresh">`. They are LAN-only.

## 5. Names

### 5.1 Reserved names

A name is refused when **any** layer has it. The check runs on create, on rename and when a random name is drawn.

| Layer | Source | Who changes it |
|---|---|---|
| Built in | `core::subdomain::RESERVED` | A release |
| Instance-wide | Settings group `reserved-names` | Admin |
| Per zone | `reserved_names` of the zone | Admin |
| Derived | App address, its former addresses (90 days after the last use) and other site bases, computed at runtime | Nobody; shown in the zone's `meta`. An admin can release a former address of the app after a warning (audited) |

The derived label is the label **directly below the site base** on the way to the other name:

| Site base | Other name | Reserved in that zone |
|---|---|---|
| `example.org` | app at `stuff.example.org` | `stuff` |
| `example.org` | app at `a.stuff.example.org` | `stuff` (a site there would be the parent of the app) |
| `example.org` | app was at `old.example.org` until a month ago | `old`: whoever took it would get bookmarks, saved passwords and browser storage of the app |
| `example.org` | app at `example.org` | nothing: a site base is never a site |
| `example.org` | another zone's site base `web.example.org` | `web` |
| `web.example.org` | app at `stuff.example.org` | nothing: not inside this base |

The settings behind the instance-wide layer fail closed: when the stored list cannot be read, no site is created until an admin has
replaced it (ADR 0047 addendum).

Reserving a name that a site already uses is refused with the list of sites (SPEC 10.3). A new app address that equals an
existing site name must stop the start with a clear message, not silently win.

### 5.2 Public Suffix List

An entry is **optional, the operator's choice, and nothing depends on it. The project files none** (ADR 0009). With an
entry for the site base `example.org`, browsers treat every `<name>.example.org` as a site of its own:

| Topic | Without entry | With entry |
|---|---|---|
| Cookies for `.example.org` | A site can set them; tossing and bombing are possible | Refused by the browser |
| `SameSite`, `Sec-Fetch-Site` between sites and app | same-site | cross-site |
| Password managers that match by domain | One match for all | Separate, once the tool has the new list |
| Passkeys for `example.org` used from a subdomain | Possible | Refused |
| Other services on the zone that share one login cookie | Work | **Break** |
| Certificates | Normal | Rate limits may count differently; ask the certificate authority about wildcards first |

So it fits only a zone that carries nothing but sites. The [guidelines](https://github.com/publicsuffix/list/wiki/Guidelines)
say that projects without thousands of users are likely to be declined, that clients pick changes up at their own
pace, and that nothing can be expedited. The hardening must therefore hold without it.

## 6. Header sets

**How a test reads this section.** Each code block whose info string is `http headers:<id>` is one complete set: one
`Name: value` per line. `{frame_ancestors}` is replaced first: `'self' <app origin>` on the LAN listener, `'self'` on the
tunnel listener. A response must carry exactly these values; every other response header must be on the test's short list
of neutral ones (`Content-Type`, `Content-Length`, `Date`, `ETag`, `Last-Modified`, `Accept-Ranges`, `Content-Range`,
`Content-Encoding`, `Vary`, `Location`, `Retry-After`, `Allow`, `Content-Disposition`, `Alt-Svc`). `Set-Cookie` is allowed
only on the answer to a right site password. `Server` and `X-Powered-By` never appear.

The sets apply to **every** response of their class: `206`, `304`, redirects, pictures and scripts too. That matters: a worker
runs under the policy of its own script response, not under that of the page. Uploaders cannot set or change a header.

### 6.1 Anonymous sites

LAN only, no scripts, nothing loaded from elsewhere. Who may make and change one, and for how long it stays: [ADR 0083](../adr/0083-sites-without-an-account.md).

```http headers:site-anonymous
Content-Security-Policy: default-src 'none'; script-src 'none'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; font-src 'self' data:; media-src 'self'; frame-src 'self'; connect-src 'none'; worker-src 'none'; object-src 'none'; base-uri 'none'; form-action 'none'; frame-ancestors {frame_ancestors}
Cross-Origin-Opener-Policy: same-origin
Cross-Origin-Resource-Policy: same-origin
Origin-Agent-Cluster: ?1
Permissions-Policy: bluetooth=(), camera=(), display-capture=(), geolocation=(), hid=(), identity-credentials-get=(), local-network-access=(), microphone=(), midi=(), otp-credentials=(), payment=(), publickey-credentials-create=(), publickey-credentials-get=(), serial=(), usb=()
Referrer-Policy: no-referrer
Strict-Transport-Security: max-age=31536000
X-Content-Type-Options: nosniff
X-Robots-Tag: noindex
Cache-Control: private, no-cache
```

| Directive | Reason |
|---|---|
| `default-src 'none'` | What is not listed is off, new directives included |
| `script-src 'none'`, `worker-src 'none'` | SPEC 6. Stops inline scripts, event handlers, `javascript:` links, and scripts in SVG and XML |
| `style-src 'self' 'unsafe-inline'` | Plain pages use inline styles; without scripts a style can do little |
| `img-src`, `font-src`, `media-src`, `frame-src` | Own files only, so a page cannot report its visitors to a third party; `data:` for embedded pictures and fonts |
| `connect-src 'none'`, `object-src 'none'` | Not needed without scripts; plugins never |
| `base-uri 'none'` | A `<base>` tag cannot redirect relative links |
| `form-action 'none'` | A static site has no use for forms; phishing has |
| `frame-ancestors` | Own pages and the app's preview. It does not fall back to `default-src`, so it must be there |

**Breaks:** all JavaScript, forms, web fonts and pictures from other servers, embedded maps and videos.

### 6.2 Account sites

JavaScript is allowed. The rule is: *load from anywhere over HTTPS, send only to yourself* (D1, ADR 0032).

```http headers:site-account
Content-Security-Policy: default-src 'self' https: data: blob:; script-src 'self' https: blob: 'unsafe-inline' 'unsafe-eval'; style-src 'self' https: data: blob: 'unsafe-inline'; connect-src 'self' data: blob:; worker-src 'self' blob:; object-src 'none'; base-uri 'self'; form-action 'self'; frame-ancestors {frame_ancestors}
Cross-Origin-Opener-Policy: same-origin
Cross-Origin-Resource-Policy: same-origin
Origin-Agent-Cluster: ?1
Permissions-Policy: bluetooth=(), camera=(), display-capture=(), geolocation=(), hid=(), identity-credentials-get=(), local-network-access=(), microphone=(), midi=(), otp-credentials=(), payment=(), publickey-credentials-create=(), publickey-credentials-get=(), serial=(), usb=()
Referrer-Policy: no-referrer
Strict-Transport-Security: max-age=31536000
X-Content-Type-Options: nosniff
X-Robots-Tag: noindex
Cache-Control: private, no-cache
```

| Directive | Reason |
|---|---|
| `default-src 'self' https: data: blob:` | Covers pictures, fonts, media and frames, from CDNs and embeds too; no plain `http:` |
| `script-src … 'unsafe-inline' 'unsafe-eval'` | The author controls the page anyway, so blocking these protects nobody and breaks common site generators; `'unsafe-eval'` also covers WebAssembly |
| `connect-src 'self' data: blob:` | **The lock.** No `fetch`, beacon or WebSocket to the app, to other services on the domain, to the LAN or to a collector |
| `worker-src 'self' blob:` | Normal workers run; service workers are refused by the server (HT-02) |
| `object-src 'none'` | No plugins |
| `base-uri 'self'` | Injected markup cannot redirect relative addresses to another host |
| `form-action 'self'` | SPEC 8.5: forms cannot post to a collector or to the app |
| `frame-ancestors` | SPEC 8.5: no foreign page can frame the site (clickjacking) |

**Breaks:** calls to external APIs, form services, analytics that send data, login popups, camera, microphone, location,
offline use through a service worker, `SharedArrayBuffer`, embedding the site or its pictures in other pages. A video embed
that checks the referrer needs `referrerpolicy="strict-origin-when-cross-origin"` on its frame. **Works:** exports of common
generators, inline scripts, modules, WebAssembly, workers, CDN scripts, web fonts, embedded maps.

#### Texts of an account

stuffcloud writes the page of a text (#51, [ADR 0064](../adr/0064-the-page-of-a-text.md)), so its headers can forbid what the page never does. The page has a policy of its own as well, with the hash of its one
style sheet. Both have to allow something.

```http headers:site-text
Content-Security-Policy: default-src 'none'; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'; frame-ancestors {frame_ancestors}
Cross-Origin-Opener-Policy: same-origin
Cross-Origin-Resource-Policy: same-origin
Origin-Agent-Cluster: ?1
Permissions-Policy: bluetooth=(), camera=(), display-capture=(), geolocation=(), hid=(), identity-credentials-get=(), local-network-access=(), microphone=(), midi=(), otp-credentials=(), payment=(), publickey-credentials-create=(), publickey-credentials-get=(), serial=(), usb=()
Referrer-Policy: no-referrer
Strict-Transport-Security: max-age=31536000
X-Content-Type-Options: nosniff
X-Robots-Tag: noindex
Cache-Control: private, no-cache
```

When its owner wants pictures and the admin allows them ([ADR 0068](../adr/0068-pictures-in-texts.md)):

```http headers:site-text-pictures
Content-Security-Policy: default-src 'none'; style-src 'unsafe-inline'; img-src https:; base-uri 'none'; form-action 'none'; frame-ancestors {frame_ancestors}
Cross-Origin-Opener-Policy: same-origin
Cross-Origin-Resource-Policy: same-origin
Origin-Agent-Cluster: ?1
Permissions-Policy: bluetooth=(), camera=(), display-capture=(), geolocation=(), hid=(), identity-credentials-get=(), local-network-access=(), microphone=(), midi=(), otp-credentials=(), payment=(), publickey-credentials-create=(), publickey-credentials-get=(), serial=(), usb=()
Referrer-Policy: no-referrer
Strict-Transport-Security: max-age=31536000
X-Content-Type-Options: nosniff
X-Robots-Tag: noindex
Cache-Control: private, no-cache
```

| Directive | Reason |
|---|---|
| `default-src 'none'` | No scripts, frames, fonts, media or requests, also when a mistake in the renderer lets something through |
| `style-src 'unsafe-inline'` | The style sheet is in the page, whose own policy allows only that one. A hash here would have to change with every version of the renderer, also for the pages that are not written again yet |
| `img-src https:` | **A picture tells the server that it is on the network address of every reader**, and when somebody read the page. It gets no referrer, so not the address of the page. That is why both the admin and the owner have to agree, and why it is off for every text at first |

Files of a text are served as those of an anonymous site (section 7).

Reasons for the other headers of all sites:

| Header | Reason |
|---|---|
| `Cross-Origin-Opener-Policy` | A page that opened the site gets no handle on its window, and the other way round |
| `Cross-Origin-Resource-Policy` | Others cannot embed files: no hotlinking, no probing of internal sites from a foreign page (D7) |
| `Origin-Agent-Cluster` | Asks the browser not to share a process between the app and same-site sites, and switches `document.domain` off. MDN calls it a [hint, not a security boundary](https://developer.mozilla.org/en-US/docs/Web/HTTP/Reference/Headers/Origin-Agent-Cluster) |
| `Permissions-Policy` | Hardware, payment and passkeys off. Not every browser supports it: an extra layer only |
| `Referrer-Policy` | HT-04 |
| `Strict-Transport-Security` | HTTPS only. Never `includeSubDomains` or `preload`: that would bind services that are not ours. Browsers ignore it over plain HTTP (dev stack) |
| `X-Robots-Tag` | Unlisted by default |
| `Cache-Control` | HT-15. The browser may keep a copy but asks before each use; shared caches keep none |

### 6.3 Protected content (password, burn after reading)

The set of the site's class, with one line replaced. It applies to every file of the site. Of a text that can be read once only its page is
sent, once, as the answer to the form; no path leads to a file of it, and its first page is one of ours (section 6.4).

```http override:protected
Cache-Control: no-store
```

### 6.4 Platform pages

Pages that stuffcloud writes itself on a site address: not found, error, interstitial, password prompt, burn confirmation,
report form. They contain **no scripts and no text from the request** (no path, no query, no name).

Without a form (not found, error, refused service worker, interstitial):

```http headers:page
Content-Security-Policy: default-src 'none'; style-src 'unsafe-inline'; img-src data:; base-uri 'none'; form-action 'none'; frame-ancestors 'none'
Cross-Origin-Opener-Policy: same-origin
Cross-Origin-Resource-Policy: same-origin
Origin-Agent-Cluster: ?1
Permissions-Policy: bluetooth=(), camera=(), display-capture=(), geolocation=(), hid=(), identity-credentials-get=(), local-network-access=(), microphone=(), midi=(), otp-credentials=(), payment=(), publickey-credentials-create=(), publickey-credentials-get=(), serial=(), usb=()
Referrer-Policy: no-referrer
Strict-Transport-Security: max-age=31536000
X-Content-Type-Options: nosniff
X-Frame-Options: DENY
X-Robots-Tag: noindex
Cache-Control: no-store
```

With a form (password prompt, burn confirmation, report):

```http headers:page-form
Content-Security-Policy: default-src 'none'; style-src 'unsafe-inline'; img-src data:; base-uri 'none'; form-action 'self'; frame-ancestors 'none'
Cross-Origin-Opener-Policy: same-origin
Cross-Origin-Resource-Policy: same-origin
Origin-Agent-Cluster: ?1
Permissions-Policy: bluetooth=(), camera=(), display-capture=(), geolocation=(), hid=(), identity-credentials-get=(), local-network-access=(), microphone=(), midi=(), otp-credentials=(), payment=(), publickey-credentials-create=(), publickey-credentials-get=(), serial=(), usb=()
Referrer-Policy: same-origin
Strict-Transport-Security: max-age=31536000
X-Content-Type-Options: nosniff
X-Frame-Options: DENY
X-Robots-Tag: noindex
Cache-Control: no-store
```

- **Why `same-origin` here:** under `no-referrer` the browser sends `Origin: null` with a form `POST`
  ([Fetch](https://fetch.spec.whatwg.org/#append-a-request-origin-header)). `edge` could then not check the origin, and it must:
  every `POST` needs the site's own `Origin`, and `Sec-Fetch-Site: same-origin` when present.
- **`'unsafe-inline'` for styles** is safe because the pages carry no foreign text. It avoids a second request that would
  need an answer on unknown names too.
- **Reserved path:** all platform routes live below `/.stuffcloud/`. `SafeRelPath` refuses names that start with a dot,
  so no upload can ever collide with or imitate them. Routes: `GET` and `POST /.stuffcloud/report`,
  `POST /.stuffcloud/unlock`, `POST /.stuffcloud/view` (burn, on such texts only). `edge` gets exactly these paths, however the client wrote them.
  Caddy asks it for the page that asks under `/.stuffcloud/text`, which no visitor can reach, and takes the header `X-Stuffcloud-Text`, in which
  `edge` names the text, off every request and every answer.
- **Interstitial without a cookie** (D2): on a public site of a zone with the setting on, a request with
  `Sec-Fetch-Dest: document` and a `Sec-Fetch-Site` other than `same-origin` gets the interstitial, status `200`. Its
  "Continue" is `<a href="">`, a same-origin navigation, and that passes. Requests without these headers (old browsers,
  bots) pass. The site content sends `Vary: Sec-Fetch-Dest, Sec-Fetch-Site`. It works alike on both listeners. A `#fragment`
  in the address is lost. The routes below `/.stuffcloud/` have none: the report page has to be reachable.
- **#111** needs a script to decrypt. It adds its own class there, within these bounds: scripts and WebAssembly only from
  files below `/.stuffcloud/`, `connect-src 'self'`, no `'unsafe-inline'` script, `no-store`, never on the origin of user content.

### 6.5 The app

Static files that Caddy serves on the app address: page, `/assets/*` and `/sw.js`. ADR 0017 leaves this set to H-01.

```http headers:app
Content-Security-Policy: default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self' data: blob:; font-src 'self'; connect-src 'self' blob:; worker-src 'self'; manifest-src 'self'; frame-src 'none'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'
Cross-Origin-Opener-Policy: same-origin
Cross-Origin-Resource-Policy: same-origin
Origin-Agent-Cluster: ?1
Permissions-Policy: bluetooth=(), camera=(), display-capture=(), geolocation=(), hid=(), identity-credentials-get=(), local-network-access=(), microphone=(), midi=(), otp-credentials=(), payment=(), publickey-credentials-create=(self), publickey-credentials-get=(self), serial=(), usb=()
Referrer-Policy: no-referrer
Strict-Transport-Security: max-age=31536000
X-Content-Type-Options: nosniff
X-Frame-Options: DENY
```

| Directive | Reason |
|---|---|
| `script-src 'self' 'wasm-unsafe-eval'` | Own files only; WebAssembly for the PDF and image tools, no `eval` |
| `style-src 'self'` | No inline styles |
| `img-src … data: blob:` | Results and previews are `blob:` pictures; the icon is `data:` |
| `connect-src 'self' blob:` | The browser itself enforces "your files never leave the browser". `blob:` is local: the PDF password tool loads its engine that way |
| `worker-src 'self'` | Tool workers and `/sw.js`; they run under this same set |
| `frame-src 'none'` | No frames yet. #58 and #55 add the site bases of the enabled zones for previews, nothing else |
| `form-action 'none'` | Forms are sent by script through the API client |

`Cache-Control` is set per path, as in ADR 0017: `/assets/*` `public, max-age=31536000, immutable`; `/sw.js` and pages
`no-cache`. The set does **not** apply to `/api/*`: `app` sets its own, stricter headers
(`crates/app/src/middleware.rs`), and Caddy must not overwrite them. It adds only `Strict-Transport-Security`.

Previews of sites in the app use `<iframe sandbox="allow-scripts allow-same-origin" referrerpolicy="no-referrer">`. That is
safe only because the frame has another origin than the app. The moderator preview (#55) uses an empty `sandbox`.

Caddy's own errors on the app address (a missing asset, `app` not running) carry the set too, with `Cache-Control: no-store`.

**Tested:** the whole end-to-end suite runs under this set in Chromium and Firefox, and a test fails when the policy refused anything
to its page (`web/apps/web/e2e/support/fixtures.ts`). Exempt are single answers in the three tests that leak on purpose: the script of a worker, of
the service worker, and the page that opens a frame (`e2e/support/policy.ts`). The smoke test of the dev stack compares what Caddy sends.

### 6.6 Considered and left out

| Not used | Why |
|---|---|
| CSP `sandbox` on anonymous sites | The [HTML standard](https://html.spec.whatwg.org/multipage/browsing-the-web.html) makes a page with both a sandbox and an opener policy a network error (Chromium 160 and Firefox 162 still loaded it, but nothing guarantees that). It would add little to `script-src 'none'`: Firefox 162 even followed a `meta` refresh in it |
| `Clear-Site-Data` on takedown | `"cookies"` clears the [whole registered domain](https://developer.mozilla.org/en-US/docs/Web/HTTP/Reference/Headers/Clear-Site-Data): it would sign people out of the app and other services. Never send it from a site address |
| `Cross-Origin-Embedder-Policy` | Would break embeds; only needed for shared memory |

## 7. Content types

**How a test reads this table.** Rows between the two `content-types` comments. Column 1: file extensions, separated by
spaces, or `*` for everything else. Column 2: the exact `Content-Type`. Columns 3 and 4: one word each.

- `inline`: served with the type of the row.
- `text`: served as `text/plain; charset=utf-8`.
- `download`: the type of the row plus `Content-Disposition: attachment` (without a file name: the browser takes it from the address).
- `refuse`: the upload fails and names the files. Nothing is stored.

The **last** extension counts, compared without case. A file without extension falls under `*`. The set of the site's class
applies to every row.

<!-- content-types:start -->

| Extensions | Content-Type | Anonymous | Account | Note |
|---|---|---|---|---|
| `html htm` | `text/html; charset=utf-8` | inline | inline | Forced UTF-8: no tricks with rare encodings |
| `xhtml xht` | `application/xhtml+xml; charset=utf-8` | inline | inline | Same CSP as HTML |
| `css` | `text/css; charset=utf-8` | inline | inline | |
| `js mjs` | `text/javascript; charset=utf-8` | text | inline | Modules need this type; as text it never runs |
| `json map geojson` | `application/json; charset=utf-8` | inline | inline | |
| `webmanifest` | `application/manifest+json; charset=utf-8` | inline | inline | |
| `wasm` | `application/wasm` | download | inline | Needed for streaming compilation |
| `xml rss atom xsl xslt` | `application/xml; charset=utf-8` | inline | inline | XML can hold scripts; CSP covers them. Chrome is [removing XSLT](https://developer.chrome.com/docs/web-platform/deprecating-xslt) |
| `svg` | `image/svg+xml; charset=utf-8` | inline | inline | Opened directly it is a document; CSP stops its scripts |
| `txt md csv tsv log yaml yml toml ini` | `text/plain; charset=utf-8` | inline | inline | |
| `ts tsx jsx vue svelte rs py go c h cpp hpp java kt swift rb lua sql sh tex diff patch` | `text/plain; charset=utf-8` | inline | inline | Source code is shown, never run |
| `vtt` | `text/vtt; charset=utf-8` | inline | inline | Subtitles |
| `png` | `image/png` | inline | inline | |
| `jpg jpeg` | `image/jpeg` | inline | inline | |
| `gif` | `image/gif` | inline | inline | |
| `webp` | `image/webp` | inline | inline | |
| `avif` | `image/avif` | inline | inline | |
| `bmp` | `image/bmp` | inline | inline | |
| `ico` | `image/x-icon` | inline | inline | |
| `woff2` | `font/woff2` | inline | inline | |
| `woff` | `font/woff` | inline | inline | |
| `ttf` | `font/ttf` | inline | inline | |
| `otf` | `font/otf` | inline | inline | |
| `mp3` | `audio/mpeg` | inline | inline | |
| `m4a` | `audio/mp4` | inline | inline | |
| `ogg oga opus` | `audio/ogg` | inline | inline | |
| `wav` | `audio/wav` | inline | inline | |
| `flac` | `audio/flac` | inline | inline | |
| `mp4 m4v` | `video/mp4` | inline | inline | |
| `webm` | `video/webm` | inline | inline | |
| `ogv` | `video/ogg` | inline | inline | |
| `pdf` | `application/pdf` | download | inline | Accounts: shown by the browser's own viewer |
| `zip` | `application/zip` | download | download | |
| `gz tgz svgz` | `application/gzip` | download | download | Never `Content-Encoding`, so nothing unpacks by itself |
| `tar 7z rar xz bz2 zst` | `application/octet-stream` | download | download | |
| `doc docx xls xlsx ppt pptx odt ods odp rtf epub` | `application/octet-stream` | download | download | |
| `exe msi msix appx dll com scr cpl bat cmd ps1 vbs vbe wsf wsh hta lnk url scf reg chm xll jar apk deb rpm dmg pkg appimage iso img docm xlsm pptm` | `application/octet-stream` | refuse | download | Programs and files that start programs (D4) |
| `php phtml php5 phar asp aspx jsp jspx cgi shtml shtm stm` | `application/octet-stream` | refuse | refuse | Nothing runs on the server; the source, often with passwords, would be public |
| `mht mhtml swf htc xap` | `application/octet-stream` | refuse | refuse | Old active formats |
| `*` | `application/octet-stream` | download | download | Unknown type: never guess |

<!-- content-types:end -->

Rules next to the table:

- **Refused files that are there after all** (planted, or from before a change of the table) are answered like missing ones.
- **Service workers:** any request with `Service-Worker: script` (Caddy looks at the name of the header only) gets `403` with the set `page`, on every site address.
- **Raw links of pastes** (#51) are always `text/plain; charset=utf-8`, whatever the file is called. The refusals do not apply to pastes.
  Their files end in `.txt`, so the table above says it and Caddy needs no rule for them ([ADR 0064](../adr/0064-the-page-of-a-text.md)).
- Caddy must not fall back to its own type list. A missing `Content-Type` is a bug: browsers then
  [still guess](https://mimesniff.spec.whatwg.org/#mime-type-sniffing-algorithm) some types in spite of `nosniff`.
- Text files in another encoding than UTF-8 show wrong characters. That is the price of the forced charset.
- The table is data in `core`, used by the unpacker, the CLI and the Caddy configuration. A test compares it with this file.

## 8. Contradictions and gaps found

"Rule here" is what applies. The issue texts were corrected on 2026-12-23; the first two columns show what they said before.
The SPEC lines and ADR 0018 (#378) are corrected too.

| Where | Problem | Rule here |
|---|---|---|
| #47, #104 against SPEC 4 | "Only the report route is proxied to `edge`." But `forward_auth` always sends a [`GET` without the body](https://caddyserver.com/docs/caddyfile/directives/forward_auth), so a typed password never arrives. | Proxy the three routes of section 6.4; SPEC 4 allows it |
| SPEC 8.5 against 16.7 | No cookie except the site password, yet the interstitial must know who has seen it. | No cookie needed (section 6.4, D2) |
| SPEC 8.6 | "Report button on every hosted site", yet Caddy serves files unchanged. | Path and platform pages instead of injected HTML (D3) |
| #51 | A client-side highlighter cannot run on anonymous pastes (no scripts), nor may it run on the app origin with foreign HTML. | Highlight when the paste is saved; the page is static HTML (`crates/text`, ADR 0064) |
| #111 | Asks for `no-referrer` on the reveal page. | Fine as long as the consume call is a `fetch`; a form would send `Origin: null` |
| SPEC 8.1, 8.4, #50 | A file-count limit is required but has no number. | D8 |
| SPEC 8.3 | Burn is "mainly for text"; a site with many files cannot be burnt in one view. | D9 |
| SPEC 8.3, #53 | "Unlisted by default" suggests a switch that no issue has. | Always `noindex` in v1 |
| #46 | "No duplicate site base" misses nested bases: site `web` in `example.org` against the base `web.example.org`. | Derived label (section 5.1) |
| SPEC 11, ADR 0006 against #104 | "Read-only apart from the tables it writes" is not something SQLite can enforce between processes. | `edge` never opens the database (ADR 0060) |
| ADR 0017 against ADR 0018 | `worker-src 'self'` is enough against "needs `worker-src blob:`". | ADR 0017 is right: the password tool works with `worker-src 'self'`. It needs `connect-src blob:` instead (section 6.5) |
| #47 | No issue covers the header set of the app itself. | Part of #47 |
| #55 | A moderator must preview a site that is already unpublished, but such a site answers like an unknown name. | Open (#55): a pull request of its own designs it; never on the app origin, never on the tunnel listener |

## 9. Decisions made

The owner decided all of these on 2026-12-23 (question SF41, option a: as recommended).

| # | Question | Decision | Rejected |
|---|---|---|---|
| D1 | How open are account sites? | Load from anywhere, send only to the own origin ([ADR 0032](../adr/0032-account-sites-load-anywhere-send-home.md)). It protects the app and other services on the domain. | Fully open; own files only |
| D2 | How does the interstitial remember a visitor? | Not at all: it is shown on every entry from outside, no cookie. | A `__Host-` cookie, shown once per site |
| D3 | Where is the report button? | A link on the interstitial and the other platform pages, plus the fixed path `/.stuffcloud/report`. | Injecting a button into every HTML page: a site could hide it, and it changes people's files |
| D4 | Program files from accounts? | Download only. | Refuse everywhere; refuse on public sites |
| D5 | How long is a deleted chosen name blocked for others? | 90 days, when its site was published at least 24 hours before (since 2026-12-24, ADR 0055); always, and for its owner too, when the site is blocked or reports about it wait ([ADR 0082](../adr/0082-reports-about-sites.md)), the second until a moderator closes them without a measure (ADR 0084). | For good; not at all |
| D6 | May the tunnel provider cache public sites? | No. A takedown works at once; all traffic reaches the operator's line. | A few minutes |
| D7 | May other websites embed files of a site? | No. | Pictures and media of public sites |
| D8 | Files per site? | 100 anonymous, 5 000 account; the admin can change both. | |
| D9 | Burn after reading for what? | Text pastes only, shown as one page. | Any site |
| D10 | Are the risks in section 4.3 accepted? | Yes, all of them. | |

D1 and the ban on service workers are expensive to reverse, so they have an ADR. The others can change with this file, the
code and the tests in one pull request; a change of D10 is the owner's decision.

## 10. Acceptance checklist

Approved by the owner on 2026-12-23.

- [x] The accepted risks in section 4.3 are acceptable (D10).
- [x] D1 to D9 are decided.
- [x] Anonymous content is never public (ZT-10), as answered in SF10.
- [x] The list under "Breaks" in sections 6.1 and 6.2 is acceptable.
- [x] Refused and download-only types in section 7 are right.
- [x] No Public Suffix List entry is filed by the project.
- [x] The issue texts named in section 8 are corrected.

A change to a header set or to the content-type table changes this file, the code and the tests in one pull request.

## 11. What was checked, and how

Browser facts come from the linked standards and MDN, read on 2026-12-23. In addition a local test server was opened with
Chromium 160 and Firefox 162, with the site sets of section 6 and these results in both:

- Both site policies load their page; styles and pictures work. Under the anonymous policy no script ran in HTML, SVG or XML, and
  the form did not post.
- Under the account policy inline scripts, modules, `eval`, WebAssembly and `blob:` workers ran; `fetch` and beacon to another
  origin did not arrive. A worker script served **without** the policy could send, which is why every response carries it.
- A service worker replaced a page and its headers; the `403` rule stopped the registration.
- A form under `no-referrer` sent `Origin: null`, under `same-origin` the real origin.
- The interstitial rule showed the page on entry from another origin and on a typed address, let "Continue" and a reload pass,
  and kept the query.

These runs used plain HTTP on `localhost`, and local security software may have touched the Firefox pages. Not checked: Safari, PDF display under the account policy, behaviour behind a real tunnel, HTTPS-only effects. #47 repeats
all of this as automated tests.
