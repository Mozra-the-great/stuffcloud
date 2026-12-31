# stuffcloud — Specification

Status: draft 0.3 (2026-11-14; draft 0.2 of 2026-11-05 planned a Node.js backend).
Decisions below come from the requirements catalogue and the owner's answers; items still open are listed in
[Decisions](#16-decisions-on-the-former-open-questions). The context, consequences and rejected
alternatives of the core choices are recorded in the [architecture decision records](adr/README.md).

## 1. Vision

stuffcloud is a self-hosted, resource-frugal web app with two halves:

1. **Toolbox**: a collection of everyday utilities (PDF, images, converters,
   network helpers, generators) that run **in the browser** wherever possible.
2. **One-click hosting**: publish text, files or small websites in seconds on a
   random or chosen subdomain, temporary or permanent, internal or public.

Look and feel: black, console-like, clean, with small pixel-art animals and
stickers that add colour (see [Design](#12-design-and-ux)).

## 2. Goals and non-goals

Goals
- **Security first**: the instance is reachable from the internet; every design
  choice below is weighed against that before convenience or development speed.
- GPLv3 for the whole project; reuse existing open-source components with
  compatible licenses instead of rebuilding them.
- Low RAM/CPU footprint on a single homelab host; tools cost the server nothing.
- Safe-by-design hosting of untrusted user content.
- Privacy by default: no trackers, no stored IP addresses.

Non-goals (v1)
- Server-side execution of user code (no containers/functions for hosted sites).
- Third-party plugins. Tools are first-party modules.
- A file-sync product (this is not Nextcloud).
- Multi-tenant SaaS operation with billing.

## 3. License and reuse policy

- Project license: **GPL-3.0-or-later** (see `LICENSE`, `NOTICE`).
- A dependency is allowed if its license is GPLv3-compatible (MIT, BSD, Apache-2.0,
  LGPL, MPL-2.0 for linked use, GPL-3.0, AGPL-3.0 with the caveats below).
- Each new dependency gets its license checked at adoption time and is listed in
  `docs/THIRD-PARTY.md` (generated from the lockfiles; CI fails when it is stale).
  Assets in neither package tree (WASM builds, model weights, fonts, data files) are
  recorded by hand in `docs/THIRD-PARTY-ASSETS.md`. Candidates in section 7 are
  **not yet verified**; check the exact version before use. Watch for licenses
  that changed between major versions (e.g. `ua-parser-js` v2 is AGPL-3.0, v1 is
  MIT) and for copyleft WASM builds (e.g. Ghostscript is AGPL).
- Rust dependencies are checked by `cargo-deny` on every PR (`deny.toml`): only
  the licenses on its allow list pass, so a new license is a deliberate edit of
  that list. The frontend has the same gate (`scripts/ci/license_gate.py`, job
  `licenses`): all npm packages, production and dev, must match
  `scripts/ci/license-policy.toml`, whose allow list equals `deny.toml`'s (a unit test
  keeps them identical). Licenses that are acceptable only for dev/build tooling are
  listed separately with a reason; an unknown or missing license fails.
- Pixel-art mascots, stickers and easter eggs are original work and are licensed
  under **GPL-3.0-or-later** like the code; no third-party brand art (see section 12).

## 4. Architecture overview

```
 LAN DNS:    app address and *.<site base>  ─► Caddy LAN listener
 public DNS: *.<site base> (public zones)   ─► tunnel ─► Caddy tunnel listener (own port)

 LAN client ──► <app address>      ──► LAN listener ──► app (Rust/axum, SQLite; LAN only)
                                                     └► static frontend (Svelte/Vite)
 LAN client ──► <name>.<site base> ──► LAN listener ──► file_server (internal + public sites)
 Internet   ──► <name>.<site base> ── cloudflared ──► tunnel listener
                                                     ├► file_server (public sites only)
                                                     └► edge (Rust/hyper, minimal;
                                                          forward_auth / few routes)
```

A *site base* is a zone or a zone's sub-level (section 5). The app address is not configured
on the tunnel listener at all; `edge` serves its routes on both listeners for the sites each
listener answers.

Components
- **Frontend**: Svelte + Vite single-page app, static build, tools lazy-loaded.
  TypeScript strict, no `any`. The API client is generated from the OpenAPI
  document of `app` (see section 10); CI fails when the generated client is stale.
  Base components and the dark Code theme come from the shared design kit kern
  (`@mozra-the-great/kern`, GPL-3.0-or-later), pinned as a release tarball with its
  sha512 ([ADR 0014](adr/0014-frontend-components-from-shared-design-kit.md)).
- **app** (LAN only): Rust, `axum` on `tokio`. Login, accounts, uploads, site
  management, moderation, admin, jobs. SQLite (WAL) for metadata. Storage behind a
  trait; default backend is the local filesystem, an S3-compatible backend can be
  added without API changes.
- **edge** (the only stuffcloud process the internet can reach): a separate,
  deliberately small Rust binary that handles exactly what public sites need from
  a server: the site-password check, burn-after-reading and the abuse report
  (sections 8.3 and 8.6). Caddy asks it via `forward_auth` or proxies only those
  routes to it. It never opens the database: `app` writes a small file for it with the
  sites that have a password, their hashes and the keys of its cookie, the texts that can be read once, and nothing about accounts. It has
  no upload, account or admin code linked in (a CI gate), so a bug there is not
  reachable from outside. It has its own [review checklist](security/edge-review.md) and fuzz targets
  ([ADR 0060](adr/0060-the-edge-process-and-its-file.md)). How to run it: [EDGE.md](EDGE.md).
- **core**: a Rust library shared by `app`, `edge` and `cli` with the domain types
  and every validation rule (paths, subdomains, quotas, roles, permissions). No I/O
  at all, so it can be tested exhaustively (section 14). Validated values are
  types that can only be built by their parser ("parse, don't validate"): code
  that holds a `SafeRelPath` or a `Subdomain` cannot have skipped the check.
- **Reverse proxy**: Caddy serves the app and all hosted sites directly from disk,
  routing by `Host` header, on two listeners: the LAN listener (app address and every
  site) and the tunnel listener (public sites and their `edge` routes only). Wildcard
  certificates per site base via DNS-01. Caddy, not stuffcloud, is the hot path for
  site traffic. Its rules are generated and the same for every instance; an empty file per
  site, written by `app`, says whether, to whom and how it is served
  ([ADR 0049](adr/0049-how-caddy-learns-which-sites-exist.md)). `app` keeps these files as the database says: after every
  change before it answers, at its start and every minute; a site that it cannot take down is an error for whoever asked and makes
  the instance not ready ([ADR 0050](adr/0050-routes-follow-the-database.md)).
- **cloudflared**: connects **only** to the tunnel listener, so only public sites are
  reachable through it. The app address is never routed through the tunnel. It talks TLS to that
  listener and verifies its certificate ([ADR 0051](adr/0051-tls-to-the-tunnel-listener.md)).
- **Jobs**: in-process scheduler in `app` for expiry cleanup, reminders, reports.
- **Deployment**: Docker Compose (app, edge, Caddy, cloudflared) in an LXC/VM on
  Proxmox; images published to GHCR; Ansible role in `homelab-infra` later.

Repository layout (Cargo workspace): `crates/core`, `crates/db`, `crates/mail` (the optional
SMTP transport and message builder, ADR 0015), `crates/passkey` (the check of WebAuthn answers with `webauthn-rs-core`, ADR 0034), `crates/oidc` (the check of what an OpenID provider answers, ADR 0043), `crates/storage` (the files of hosted sites, ADR 0048), `crates/text` (the page of a hosted text, ADR 0064), `crates/app`, `crates/edge`, `crates/edge-db` (the file between `app` and `edge`, ADR 0060), `crates/cli`; `fuzz/` (cargo-fuzz targets, own workspace);
`web/` (pnpm workspace: `apps/web` Svelte + Vite SPA, `packages/tools`,
`packages/api-client`). `crates/core`, `crates/db`, `crates/mail`, `crates/passkey`, `crates/oidc`, `crates/storage`, `crates/text`, `crates/app`, `crates/edge`, `crates/edge-db`, `fuzz/` and the
`web/` scaffold exist so far; `cli` is added in the phase that needs it
(section 15). The SQLite driver is `rusqlite` (ADR 0001, addendum).

Stack rationale (decision 9 in section 16): the instance is exposed, so security
and a small footprint outweigh "one language end to end". Rust gives memory
safety without a garbage collector, a small dependency tree that `cargo-deny`
can gate, one static binary per service in a `distroless` image without shell or
interpreter, CPU-heavy work (Argon2id, archive extraction, hashing) off the
request path via `spawn_blocking` instead of blocking an event loop, and a type
system that enforces validation and exhaustive permission checks. The frontend
stays Svelte/TypeScript because the tool libraries are JavaScript/WASM and run in
the browser anyway. The language does not prevent logic bugs (authorisation, path
handling, headers); those are what the test strategy in section 14 targets.

## 5. Network zones, domains and addressing

Decided in [ADR 0009](adr/0009-zone-model-and-shared-domain-isolation.md) (owner answer to
SF5, issue #117), which replaces the zone parts of ADR 0002. No domain, service name or
address is hard-coded anywhere: zones are admin data, the app address is deployment
configuration, and every example uses the RFC 2606 names (`example.com`, `example.org`,
`example.net`).

### 5.1 App address
- The app (tools, login, editor, admin) has its own address, set in deployment
  configuration (environment variable) because the proxy needs it at boot, for example
  `example.org` or `stuff.example.org`.
- It is served only on the LAN listener and never through the tunnel (section 5.4).
- It may share a registrable domain with site zones and may even be the apex of a zone.
  It can never be a site: if it lies inside a site base, its label is reserved in that
  zone automatically (derived from the configuration at runtime).
- Because sites can then be same-site with the app, the app is hardened instead of relying
  on a domain boundary (section 5.5).

### 5.2 Zones
- **Site zones** are an admin-managed list (**Admin > Zones**), any number per instance. A
  zone is a DNS zone the operator controls, for example `example.com`.
- Optional **sub-level** per zone: one label (for example `web`), so sites are
  `<name>.web.example.com` while the rest of the domain stays untouched. The *site base* is
  `<zone>` or `<sub-level>.<zone>`; the site base itself is never a site. No two zones have the same. A domain has at
  least two labels, and at most 189 characters with the sub-level, so that every name fits in front (ADR 0047).
- Per-zone settings (each has a default; none is a special case in code):

  | Setting | Default | Meaning |
  |---|---|---|
  | Enabled | on | a disabled zone serves nothing and accepts no new sites |
  | Who may host | roles `user` and above | roles allowed to create sites; an optional allow-list of accounts replaces the role rule ("trusted accounts only"). A change says how many published sites lose the right, and in its dry run too (ADR 0078) |
  | Anonymous hosting | off | anonymous clients may create (internal) sites here |
  | Public sites | off | signed-in users may choose `public` per site in this zone (anonymous sites are always `internal`); needs public DNS and the tunnel |
  | Reserved names | empty | extra names for this zone, on top of the built-in and instance-wide lists |
  | Sub-level | none | see above |
  | Interstitial | on | warning page before public sites of this zone (section 16.7) |
  | DNS provider | none | reference to the DNS-01 credentials; the secret stays in deployment configuration |

- Recommendation (documentation, not code): on a zone that already carries other services
  with a login, allow only trusted accounts, no anonymous hosting, and reserve the names of
  those services (cookies those services set for the whole domain reach every site there;
  see section 8.5).
- The first-run setup asks for the first zone, unless the bootstrap configuration
  (section 10.7) already defines one.

### 5.3 Sites, names and visibility
- **Visibility is per site:** `internal` (served only to the LAN) or `public` (served to the
  LAN and through the tunnel). The owner chooses it when creating the site and can change
  it later, within the zone's settings. Public needs an account and a zone with public
  sites enabled (default off, so a signed-in user chooses `internal` or `public` per site only
  where the zone allows public sites). **Anonymous sites are always internal**, in every zone
  (section 6; owner answer SF10, ADR 0009 addendum "visibility").
- **Sites without an account** (#54, [ADR 0083](adr/0083-sites-without-an-account.md)): where the zone allows them, `POST /api/v1/anonymous-sites` with a zone makes one and shows its key once.
  Whoever sends the key (`Authorization: SiteKey <key>`) fills, publishes, takes down and deletes the site at `/api/v1/anonymous-site`, and nothing else: the name is drawn, and there is no way to a public
  address, a text, an archive, a password, an edit link or an account. Both work from the local network only. A lost key is lost. When the zone closes, its sites are offline at once.
- Subdomain: randomly generated (10 symbols from a 32-symbol lowercase alphabet
  without `l`, `o`, `0`, `1`: 50 bits of entropy, above the 40-bit minimum) or, for
  accounts, a chosen name subject to the reserved names. Rules, implemented in
  `crates/core/src/subdomain.rs`: 3 to 63 characters of `a-z`, `0-9`, `-`; no
  hyphen at either end; no `--` at positions 3 and 4, so no Punycode (`xn--`)
  labels and no homograph look-alikes; ASCII only. User input is trimmed and
  lowercased before the check, nothing else is transliterated.
- Reserved names, all applied together: the built-in list in `core` (`www`, `app`,
  `admin`, `api`, `mail`, `wpad`, `autoconfig`, `mta-sts`,
  `openpgpkey`, ...), the instance-wide list (admin settings), the zone's own list, and the
  app address's label when the app lies inside that site base.
- The label of another zone's site base is reserved in the same way when that base lies inside
  this one. A chosen name of a deleted site stays reserved for its last owner for 90 days when the site was published at least 24 hours
  before; otherwise it is free at once (ADR 0055), as soon as the files of the site are gone (ADR 0056). It stays reserved also when the zone is deleted
  and made again; without the account nobody can take it until then (ADR 0047). The name of a site that is blocked, or that reports are waiting about, is held for nobody in any case (ADR 0082), the second only until a moderator closes the reports without a measure (ADR 0084). An admin can release it earlier.
- A former address of the app is reserved like the current one for 90 days after the app last ran there, also when the clock is wrong at
  the start after the move (ADR 0055). An admin can release it earlier
  with a confirmation of its own (`former_app=true`); the address the app has now never (ADR 0052).
- An account has at most 100 names, its sites and the names held for it together (settings group `quotas`,
  `sites_per_account`; ADR 0047 addendum). A held name counts while a zone has its site base (ADR 0055). An admin can give one account a limit of its own, more or less, down to 0
  (`/admin/users/{login}/limits`). It is looked at for new names only and deletes nothing (ADR 0053).
- A name is unique per site base. Each site is its own origin.

### 5.4 Listeners, split-horizon DNS and the tunnel
- Caddy has two listeners. The **LAN listener** answers the app address and every enabled
  site. The **tunnel listener** is a separate port reachable only by the tunnel connector
  (an internal network, not published on the host); it answers only `public` sites and
  their `edge` routes. It speaks TLS 1.3 only, also inside that network, with a certificate of an
  authority that Caddy makes and renews itself; the connector trusts that authority and never
  skips the check ([ADR 0051](adr/0051-tls-to-the-tunnel-listener.md)).
- Whether a request came from the internet is decided by the listener it arrived on,
  **never by a header** (`Host`, `X-Forwarded-*`, `Forwarded`, tunnel headers). On the
  tunnel listener an internal site, the app address and an unknown name get the same
  response, so the tunnel reveals no internal names.
- Deployment pattern (documented, configured outside stuffcloud): LAN DNS resolves the app
  address and `*.<site base>` to the LAN listener; public DNS resolves `*.<site base>` to
  the tunnel, only for zones with public sites. The app address has no public record that
  points to the tunnel, and the tunnel ingress does not route it.
- Certificates: a wildcard per site base via DNS-01 (a sub-level needs its own
  `*.<sub-level>.<zone>`), plus one for the app address. The DNS provider is a Caddy plugin,
  configured per zone (Cloudflare first).

### 5.5 Isolation when the app shares a domain with sites
- Every cookie stuffcloud sets uses the `__Host-` prefix (`Secure`, `Path=/`, host-only):
  app sessions, CSRF, OIDC state and the `edge` site-password cookie. **No cookie carries a
  `Domain=` attribute**; a CI check enforces it (section 14).
- The app reads only its own `__Host-` cookie names and ignores all others, so cookies a
  hosted site sets for the parent domain ("cookie tossing") have no effect.
- Every state-changing request (methods other than `GET`, `HEAD`, `OPTIONS`) with cookie
  authentication needs an `Origin` header equal to the app origin and a valid CSRF token; a
  missing or foreign `Origin`, or a `Sec-Fetch-Site` other than `same-origin` when present,
  is refused. `SameSite=Lax` stays but is not a defence against same-site hosted sites.
- The app sends no CORS headers that allow a site origin.
- A **Public Suffix List** entry for a zone is optional, the operator's choice, and nothing
  depends on it; the project does not file one. The threat model (H-01) describes its
  effect.
- Accepted residual risk: a hosted site with scripts can fill a visitor's cookie jar for
  the parent domain so that their requests to the app fail until the cookies are cleared
  (denial of service, no data leak). Operators who host untrusted scripts on the app's
  domain can restrict that zone to trusted accounts, use a sub-level or another zone, or
  request a PSL entry.

## 6. Users, roles and authentication

The threat model, the check against OWASP ASVS level 2 and the accepted risks are in
[`docs/security/auth.md`](security/auth.md) (A-13).

Roles
- **Anonymous**: all tools; **internal sites only**, on zones that allow anonymous
  hosting; from the local network only; temporary only; smallest quota; no JavaScript in hosted content.
- **User**: everything anonymous can, plus public sites (where the zone allows them and
  its "who may host" setting includes the account), permanent hosting, JavaScript in
  sites, site management, builder projects, API tokens.
- **Moderator**: handles abuse reports, takedowns, blocklist entries.
- **Admin**: all of the above plus users, quotas, zones, tool toggles, settings.

Authorisation (A-07, ADR 0005 addendum "Authorisation")
- One function decides, `stuffcloud_core::policy::decide`: (subject) x (requirement) -> allow or
  deny, deny by default. The subject is anonymous, an account with a session, or an API token
  with its owner. Roles are ordered (`user` < `moderator` < `admin`); a higher role has
  everything a lower one has.
- A **permission** is an area of the API at a level, `<area>:<read|write>`, which is also the
  token scope (SPEC 10.4); `write` includes `read`. The areas are `sites`, `account`, `tokens`,
  `admin:zones`, `admin:users`, `admin:settings`, `admin:blocklist`, `admin:tokens`, `admin:audit` and
  `moderation`. The matrix (the lowest role for each permission, and whether anonymous clients
  have it) is data in `crates/core/src/policy.rs`; [`docs/api/permissions.md`](api/permissions.md)
  is generated from it together with the route table, and a test fails when the file is stale.
  In short: anonymous clients may create sites (`sites:write`, narrowed by the zone rules
  below); `user` has `sites`, `account` and `tokens`; `moderator` adds `moderation` and
  `admin:blocklist`; `admin` has everything.
- Every route is registered together with its **requirement**: `public` (probes, the API
  description, the CSRF token endpoint, settings groups the client needs before it logs in),
  `session` (a browser session of a person, for example logout) or a permission. There is no
  way to register a route without one; a startup check fails when an OpenAPI operation has no
  declared policy, and a test enumerates every operation against every kind of caller.
- A **token** has the permissions its scopes grant that its owner's role also has: it never
  exceeds its owner, and its admin scopes stop working the moment the owner is no longer an
  admin (the role is read at every request). A **service account** has no session, only
  tokens.
- **Zone rules** (SPEC 5.2) narrow `sites:write` per zone in one function,
  `stuffcloud_core::hosting::may_host`: a disabled zone accepts nobody; anonymous clients host
  only where the zone allows it, only internal, only temporary and without JavaScript; an
  account hosts when its role is in the zone's "who may host" roles, or, when the zone has an
  allow-list, only when it is listed (the allow-list replaces the role rule); public sites need
  the zone to allow them. No zone is special.
- A refusal is 401 for a client that is not logged in and 403 for one that is. Every refusal is
  counted (`stuffcloud_auth_rejections_total{reason}`); a refusal of an authenticated account is
  also written to the audit log (internal ids only, no login name or address, at most once a
  minute per account and rule). So is a request to issue a token that is refused because of who
  asks (ADR 0023), and a step-up, a password change or a new passkey of a session that is refused
  (ADR 0039). A role change ends every session of the account.
- **A former admin** (#388, ADR 0037): an account that was an admin gets reset links only from the host, like an
  admin, until the operator allows them again (`stuffcloud-app user allow-reset-links`). With a lower role the
  invitations the account made are revoked, and a person's API tokens with a scope beyond the role. Service accounts stay; the
  answer names those to look at (`service_accounts_to_check`: more than the role `user`, or a token beyond the role) and the API tokens that go (`affected_tokens`),
  in a dry run too.
- **Account administration** (A-09, ADR 0033): an admin lists the accounts of persons (search in the login
  name and the address, role, state, pages by login name) and sets the role and the state of one,
  `active` or `disabled`. Disabling ends its sessions, API tokens with what they made, sign-in
  challenges, reset link and invitations in the same transaction; enabling gives none of them back. Its
  sites are offline while it is disabled, and come back as they were (ADR 0050). A
  disabled account answers a login exactly like a wrong password, and no reset link, passkey or
  second factor lets it in. The last usable admin (a person, active, with a password) can neither be
  demoted nor disabled, by nobody and in no order of parallel requests; nobody changes their own role
  or state through the API; both refusals are counted and audited. A change needs a session with a fresh
  step-up, never an API token. Passkeys and the authenticator stay and work again after enabling.
- **Reading the audit log** (A-09, ADR 0035): `GET /api/v1/admin/audit` with `admin:audit:read`, newest first,
  with filters for actor, action, object, category and time, and pages that continue after a row id; a request looks at
  20,000 rows at most, so a page can be short and still have a `next`. It shows
  the internal ids the rows hold and adds no names. No route writes or deletes a row; rows older than 12
  months go with the periodic purge, all but the newest. The retention is deployment configuration
  (`STUFFCLOUD_AUDIT_RETENTION_DAYS`, 90 to 3650), so an admin session cannot shorten it.

Authentication
- Local accounts: e-mail + password (Argon2id), **passkeys (WebAuthn)**,
  **TOTP 2FA**, recovery codes.
- Second factor (A-05, ADR 0020; TOTP and recovery codes, and passkeys, see below):
  TOTP (RFC 6238: HMAC-SHA1, 6 digits, 30 s, a code is good for one step either way and only
  once), enrolled in two steps (`POST /api/v1/account/totp` shows the secret and its `otpauth://`
  URI once, `POST /api/v1/account/totp/confirm` with the first code activates it, shows the
  **10 recovery codes** once and ends the other sessions; an enrolment waits **15 minutes** for its
  first code and only the session that started it can confirm it). Recovery codes: 80 random bits
  each, stored with a random salt of their own and hashed, single use,
  `POST /api/v1/account/recovery-codes` replaces the set,
  `GET /api/v1/account/second-factor` shows the state, how many are left and the wrong codes in a
  row (`failed_attempts`, `last_failed_at`). The TOTP secret is
  needed to check a code, so it is stored, encrypted with the secrets key of section 10.2 and bound
  to its account and credential; it never leaves the enrolment answer and is in no log or audit row.
  Without a secrets key it is stored as text, with a warning at every start; the first start with a
  key encrypts what is there and removes the text from the file. When the key is lost, a code is
  answered `503 second-factor-unavailable` and nothing is counted; recovery codes and the operator's
  reset work (ADR 0020 addendum, #350). An account can start six enrolments in a row, then it waits, at
  most a minute (ADR 0039). Login: a right password for an account with a second factor
  answers `202` with a challenge (5 minutes, 5 wrong codes or passkeys, single use; a password change, a
  password reset, a change of role or the removal of a passkey ends it) and starts no session;
  `POST /api/v1/auth/login/second-factor` completes it (the use of the code and the new session are one transaction, and an error of the server costs neither the code nor a try, #305; the answer says how many recovery codes are left when one was used, a step-up's too; a wrong code, or an unknown, used-up or expired challenge, is one `401 invalid-credentials`; a paused app is `429` with `Retry-After`, a locked one `403 second-factor-locked`). Wrong codes
  are throttled with the password throttles (same account count) and counted per account for good
  (a persistent count of wrong codes in a row, reset only by a right code or recovery code: after 5
  the authenticator app is paused for a wait that doubles from 1 minute to 6 hours, at 20 it is
  locked and only a recovery code or `2fa-reset` helps; a **rolling cap** that a right code does
  not clear allows at most 10 wrong codes of the app in any 24 hours, then `429` with
  `Retry-After` until the oldest is a day old (when a pause ends later, its wait, #291); recovery codes are never held back; each
  wrong one is the unsampled audit event `login.second_factor_failed`, a refused passkey as the second step
  `login.second_factor_passkey_failed` (ADR 0041), a right password that waits for the second step is `login.second_step_started`
  and a wrong code at the set-up `totp.confirmation_failed`, each at most once a minute per account (#43), and the owner gets a mail at
  the 6th and at the lock when a mailer is set up; a code that was not checked because the app is
  paused costs the client address one failure; ADR 0020 addenda). A step-up, the confirmation
  of an authenticator and switching it off give the session new tokens (the old ones are dead, the
  new CSRF token is in the answer). **Step-up**: a route declared
  with `StepUp` (managing the second factor, changing the password, an admin's reset link, a person's role and state, writing
  the `smtp`, `signup` and `second-factor` settings groups) needs a session that logged in
  or confirmed its password (and code) with `POST /api/v1/auth/step-up`, or a passkey, in the last 5 minutes;
  otherwise `403 step-up-required`; a token never passes. The operator's way back in is `stuffcloud-app
  2fa-reset <login>` (and `2fa-status <login>`, which shows the counts of wrong codes) on the host.
- **A second factor that the instance asks for** (#514, ADR 0077): the settings group `second-factor` has `required_for`: `nobody` (the
  default), `administrators` or `everybody`. An account that it names, that has a password, and that has neither an active
  authenticator app nor a passkey can only read its own account and factors, confirm itself, set one up, log out and delete itself.
  Everything else that needs an account answers `403 second-factor-setup-required`, its API tokens reach public routes only (they
  work again afterwards), and the web page leads to `/account/second-factor`. It is read with every request and in every write, so
  it counts at once for whoever is logged in. Service accounts, visitors of sites and edit links are not concerned, and accounts
  without a password here are left to the provider (`amr` and `acr` are not read). Nobody turns it on for the own account without
  having a factor (`409 own-second-factor-missing`); the host may. Every write and dry run says how many accounts have to set one up
  (`factor_demand`).
- **A deadline for that** (#566, ADR 0080): `deadline_days` of the same group, 1 to 365, 30 by default. The time counts while the app runs, is used up
  once, and is compared each minute with who lacks a factor. Afterwards the account is locked: a login with the right password answers
  `403 second-factor-overdue` and starts no session, a session from before can only log out, tokens stay as they were, sites and edit links go on.
  An admin releases it (`POST /api/v1/admin/users/{login}/second-factor/release`, `stuffcloud-app user release <login>`), which gives the
  whole time again and ends the sessions from before; being disabled gives none. An admin is never locked while no other usable admin is in time. The page of the second factor says until when there is
  time, a mail reminds once, and the list of accounts says who lacks a factor and who is locked.
- **Accounts that log in through the provider only** (#526, ADR 0081): `PUT /api/v1/admin/users/{login}/sign-in` with `provider_only`
  (`stuffcloud-app user sign-in <login> any|provider-only`, the list of accounts). It removes the password, the passkeys, the authenticator app, the recovery
  codes and the reset link for good and ends all sessions; the dry run names them. The database refuses to store any of them again and a session that did not begin
  at the provider (`409 provider-only`). Such an account can be used for `access_days` (settings group `provider-only`, 1 to 90, 7 by default) after its last login,
  confirmation or link there, decided at each request: then its sessions are over and its API tokens wait (`403 provider-login-required`) for the next login. Lifting it gives nothing back and
  revokes tokens that waited; the others go on without that limit. An account without a link to the provider of the settings cannot be restricted (`409 no-linked-provider`), nor the last admin with a password
  (`409 last-admin`), nor the own account. Whether a second factor is asked for is the provider's business then. `new_accounts` of the group, off by default, restricts accounts that a first login makes.
- **Passkeys** (A-04, ADR 0031; API, host CLI and web pages): user verification is always
  required, so a passkey is two factors in one. It **logs in alone**, without a login name and without a
  code (`POST /api/v1/auth/passkey/options`, then `POST /api/v1/auth/passkey`), completes the second
  step after a password, and is a **step-up** of its own (`/api/v1/auth/step-up/passkey`). An account
  with a passkey no longer logs in with the password alone; its first second factor brings the recovery
  codes. Adding (`/api/v1/account/passkeys/options`, then `POST /api/v1/account/passkeys`) and removing
  one need a fresh step-up and end the other sessions, and a rename needs one too (#415, ADR 0042); at most 20 per account; the last way to log in
  cannot be removed (`409 last-login-method`), nor the last factor that can pass a second step that an unusable passkey keeps on (`409 last-second-factor`). Challenges live in memory: random, single use (a wrong
  answer uses them up too), 5 minutes, bound to the purpose and the session or password step, and
  bounded in number per client address, session and account. Every failed login is the same `401`. The relying party id and the
  only origin come from the app address, never from a header; on an IP address or plain `http` (except
  `localhost`) the feature is off (`passkeys` in `GET /api/v1/features`), and after a change of the host
  the old passkeys are listed as not usable while the second step stays on; so is one whose key this version cannot check (Ed25519, ADR 0034). A signature counter that
  goes back is refused and audited, at most once a minute per passkey. A password reset keeps passkeys, and its page says so; `2fa-reset` removes them;
  `stuffcloud-app passkey list|get|rename|delete` works on the host.
- **Changes of a way to log in** (#361, #415, ADR 0040, ADR 0042): when a passkey is added or removed, the authenticator app is turned on or off, the
  recovery codes are renewed, or the password is changed or reset, or when a session (or the operator) makes an API token or gives one a new secret, more scopes or a later end, the owner gets a mail in German and English (at most
  three per kind and hour, no secret, nothing that acts), and the account page lists the last ones, with or without
  mail (`GET /api/v1/account/sign-in-changes`; `stuffcloud-app sign-in-changes <login>` on the host). The change never waits for the mail, and a mail that waits for a retry holds up nobody else's.
- **OIDC** (A-06, ADR 0043, set-up in `docs/OIDC.md`), generic, with **authentik as the primary and
  only tested provider** (a real one in the CI job `authentik`). Authorization code with PKCE; a person is issuer and subject, never an e-mail address or a name; ID
  tokens signed with RS256 or ES256; every endpoint on the origin of the issuer. In the homelab OIDC is the preferred login.
  Roles can come from group claims (configurable mapping, e.g. `stuffcloud-admins` -> admin), set at every login through
  the provider. Local accounts stay available, and one usable local admin always remains. Every login that fails is the same `401`,
  a provider that does not work, or does not take our client secret, is `503` and never counts as a wrong password (#448); the open logins and the requests to the provider are bounded.
  `GET /api/v1/features` names the button (`oidc`); `stuffcloud-app identity list|unlink` works on the host.
  Linking needs a new login at the provider like a step-up, and says once whose account it was, if the provider names it; a write that changes or removes the
  issuer says how many accounts lose this login (`lost_logins`, ADR 0054), and the page asks before it.
- Sign-up mode (settings group `signup`, default `invite-only`): `open`, `invite-only` (an admin
  invitation, single use, 1 to 720 hours, optionally for one e-mail address), or `oidc-only` (no
  local registration). A registration logs the new account in. Changing the mode needs a browser
  session with a fresh step-up, never an API token (#320, ADR 0026). An invitation that an API
  token created is revoked with the token (revoked, rotated, or in a cascade) while nobody has
  redeemed it (#320, ADR 0025 addendum).
- Local accounts (A-03, ADR 0005 addendum "local accounts"): the login name (3 to 32 of
  `a-z 0-9 . _ -`, lowercase only) is the natural key; the e-mail address is optional for
  admin-created accounts, required for a registration, stored in lowercase and unique. Login with
  the login name or the address. Passwords are hashed with **Argon2id** (OWASP parameters by
  default: 19 MiB, 2 iterations, 1 lane; deployment configuration `STUFFCLOUD_ARGON2_*`, the
  start-up log reports the time of one hash for calibration) in their NFKC form, at most as many
  at once as the host has cores. Policy: length based (at least 12 characters by default,
  configurable down to 8, at most 256), not the login name or the address, not one repeated
  character, not easy to guess (only a common word, a name of the account or the instance, rows of
  keys, repetitions, dates and a few more characters; ADR 0076), and not on the operator's optional
  offline list of breached passwords (`STUFFCLOUD_PASSWORD_BLOCKLIST_FILE`; stuffcloud never sends a
  password or its hash anywhere). The same holds for the password of a site, which needs 8 characters.
- Account enumeration: an unknown login name or address, a service account, a disabled account and a wrong password
  get the same answer after the same work (one Argon2id check against a dummy hash). Login
  attempts are throttled in memory (never stored or logged): per client address (behind the
  proxies named in `STUFFCLOUD_TRUSTED_PROXIES` the forwarded address, IPv6 by /64) 20 free
  failures, per account 10 (counted by the typed login name and, once found, by the account
  itself, so its name and address share them), then waits that double up to 15 minutes; an
  address that logged in to the account within 30 days is not slowed down by the per-account
  rule, except behind an unlisted proxy (a private or loopback peer and no proxy list; with a list,
  a peer off it that sends forwarding headers, or a listed one whose `X-Forwarded-For` names no
  client or names hops beyond it, #307, #327; it also logs a warning). A step-up, the
  confirmation of an authenticator and a password change come from a session and have a count of
  their own per account with the same numbers and no exempt address, which failed logins do not
  raise (#305, ADR 0027); "log out everywhere" and a password reset clear it (#331). Attempts are reserved before the check, so parallel requests get no more
  checks than sequential ones (`free + 1` per key), and the password-hashing queue is bounded
  (beyond it 429 at once). It is a backoff, never a lockout; the trade-off is in the ADR
  addendum. Registrations: 5 per address, then waits up to an hour. Argon2id parameters below
  OWASP's minimum pairs are refused.
- Password reset: a reset token is single use, valid for 60 minutes, stored as a hash, and ends
  every session **and every API token** of the account (with what they made) when redeemed.
  Without SMTP an admin issues the link (`POST /api/v1/admin/users/{login}/password-reset`, only
  from a browser session with a fresh step-up, never with an API token: #299, ADR 0025) or the operator
  does on the host
  (`stuffcloud-app reset-link <login>`; for an admin account only the host command issues one,
  and only a link of the host command is redeemed for an admin account: a promotion to admin
  deletes the account's other link, #307);
  with SMTP (A-10, ADR 0015) the account asks for it itself: `POST
  /api/v1/auth/password-reset/request` (login name or address, language `de` or `en`) answers `202`
  with no body for every name, known or not, an admin, an account without an address or a service
  account, and mails the link, in plain text and only to the address stored for the account, after
  the answer. Per client address 5 requests are free, then waits up to an hour; an account is sent
  at most one link per 5 minutes and three an hour, and a valid link of an admin or of the host
  command is not replaced;
  admin accounts get no link by mail. Without SMTP the request is `409
  mail-not-configured` and `GET /api/v1/features` says `"mail": false` (it also names the shortest new password,
  `password_min_length`, #347, and whether passkeys work at the app address). A password change needs the
  current password, ends the account's other sessions and voids an open reset link; it leaves
  the account's API tokens alone. A login whose password check overlaps a reset or a change
  starts nothing once the new password is stored (#307); a password change or a step-up that
  overlaps one writes nothing either (#327).
- Web pages (#141, ADR 0030): `/register`, `/password-reset` and `/account/password`. The secret of an invitation or reset
  link leaves the address before the page draws and goes into the body of the one request that uses it. Which
  way is offered comes from the API (sign-up mode, `mail`); the pages say which sessions and API tokens end, and
  whether an account exists is said only where the API does (`taken` at a registration).
- Web page of the second factor (#347): `/account/second-factor` shows the state, sets the authenticator app up (QR code
  and secret as text), makes new recovery codes and turns the second factor off. Before each of these it says what ends: sessions
  elsewhere (not with new recovery codes), never API tokens. The secret and the codes are in the memory of the page only and
  leave with the step that shows them. When the answer to the first code is lost, the page finds out what became of it and leads to
  new recovery codes. The step-up is asked for when the server wants one.
- Web pages of the passkeys (#34, ADR 0031): the login offers a passkey as the first step when the instance has them, and as the
  second one after the password; `/account/passkeys` lists, adds, renames and removes them; every confirmation of a session takes
  one in place of the password. The browser is asked only after a press of a button (no autofill). Without WebAuthn a text says
  so and the password with a code does everything. The recovery codes of the first passkey are shown once.
- Web page of the own API tokens (#418): `/account/tokens`, linked from the account page, lists them with name, first characters,
  rights in words, when they were made and last used, and their end. It makes, changes, rotates and revokes one, and revokes all. It
  offers only the rights the role can give; the server decides. Before something is taken away a dry run says which tokens go
  with it, also those of other accounts. A secret is shown once, in the step that made it, and leaves with it. The admin area
  uses the same parts for the tokens of others, on the routes below `/api/v1/admin`.
- Web page of the own data (#41, ADR 0045): `/account/data`, linked from the account page. It downloads the copy of the account with the files of its sites (a ZIP archive, ADR 0058) and checks that it
  is whole before the browser saves it; the page keeps nothing of it. Before the deletion a dry run shows what goes, the page adds what
  stays (log, backups, remains in the file), and the login name is typed. The deletion names the account of that answer (`If-Match`), so it
  never hits the one that somebody signed in to in another tab meanwhile (#453). The last usable admin gets the reason and the way to the
  people. After a lost answer the session says what became of the account. The page of the people in the admin area deletes with the same step.
- Web page of the storage of the own sites (#50, ADR 0062): `/account/usage`, linked from the account page. It shows the storage and the number of
  sites with their limits, and for each site the size and the files of the published and of the new version. `/admin/usage` lists all accounts, the most
  storage first, with the way to the limits of each, and says how much room the disk has (`/admin/usage`, `/admin/usage/disk` below `/api/v1`).
- Admin area, part 1 (#39, #152): `/admin` leads to a page per settings group (`/admin/sign-up`, `/admin/mail`,
  `/admin/reserved-names`, `/admin/token-limits`, `/admin/season`) and to the stored secrets (`/admin/secrets`). Every write
  names the version the visitor has seen (`If-Match`, or `If-None-Match: *` for a group that was never written). When
  somebody else was faster (`412`), the page shows both versions and writes nothing until the visitor has decided; a lost
  answer is looked up the same way. "Preview" is a dry run, "Reset to the default" is the `DELETE`, after a question. Another issuer of the single sign-on is saved after a question too. The
  password of the mail server is a reference, a new value, the stored one or none; only the time it was set is shown,
  what is typed is in the memory of the page only, and without a key for secrets the field is off and says why.
- Single sign-on in the web app (#36, ADR 0043): the login page has a button with the name of the settings, `/login/oidc` finishes
  the login and asks somebody new for a login name when theirs is taken, `/account/provider` links and unlinks, a session can be
  confirmed at the provider, and `/admin/single-sign-on` is the page of the group `oidc`. What the provider sends leaves the address first,
  and is sent on without a click only when this tab began the trip and showed no other page of the app since (ADR 0054).
- Admin area, part 2 (#39): `/admin/invitations` (list, create, withdraw), `/admin/reset-link` (a link for one account, by its
  login name), `/admin/service-accounts` (list, create, role, delete, and the tokens of one: create, change, rotate, revoke) and
  `/admin/tokens` (the tokens of all accounts, which can only be revoked there). A link or secret is shown once, in the step
  that made it, and leaves with it; it is in no address, storage or message. A write names the version it is about; when it
  is another one (`412`) nothing is done and the list is read again. Before a token is revoked or rotated, a dry run says
  which others go with it. After a lost answer the list says what became of it, and when a link or secret was made that
  nobody has, the page says so.
- Admin area, part 3 (#39): `/admin/users` lists the accounts of persons (search, role, state, page by page), gives a role,
  disables and enables. Every change is a dry run first, after the step-up: the page says what ends, how many sites go offline or come back, that the reset links of a
  former admin come only from the host (ADR 0037) and which service accounts stay and should be looked at
  (`service_accounts_to_check`, #399). The own account has no buttons, and the refusal for the last admin is explained. After
  a lost answer the account itself is read. A button ends all sessions of a person, with API tokens and edit links on request (#512). `/admin/tools` has a switch per tool of the build (settings group `tools`, ADR 0038), and
  `/admin/legal` the operator's texts for `/imprint` and `/privacy`, with a list of what is still missing (ADR 0044).
- Admin area, part 4 (#39): `/admin/audit` shows the audit log, newest first, filtered by who acted, action, object, category
  and time (ADR 0035). An answer of the API can be short or empty although there is more, so the page asks on until it has
  enough rows, says that it is searching, and can be stopped and go on. Actions have names in both languages; one that the page
  does not know is shown as the server writes it, and a test compares the names with the actions in the server's sources. An account is
  found by its login name; the rows hold only its number, which the lists of accounts show too. A token of a service account can get other scopes or
  another expiry, and all tokens of any account can be revoked at once, after a dry run that names what goes. A new role, of a
  person or a service account, names the tokens it revokes (`affected_tokens`), and one of a service account those that work again
  (`woken_tokens`). The filters of the audit log and of the accounts are closed at first and named while they are set, so the list comes first. A settings group that is managed as code says
  so before it is edited. The list of invitations says who made each one.
- A request writes only while its session or API token still holds: the write transaction looks it
  up again, and one that was ended, revoked, rotated or expired while the request ran (its body
  arrived slowly, say) gets 401 and changes nothing, an idempotent write or a dry run included (#327).
  A token that lost a permission meanwhile (narrowed, or its account was demoted) gets 403 and
  changes nothing either (#334).
- Sessions: `__Host-` prefixed, HttpOnly, Secure, SameSite=Lax cookies, host-only on the
  app address (no `Domain=` attribute); `Origin` check and CSRF token on every
  state-changing request (section 5.5). Session tokens are random, stored only as hashes,
  end after an idle and an absolute timeout (deployment configuration, defaults 8 hours and
  7 days), are never reused across a login (fixation) and end on logout, "logout everywhere"
  (`DELETE /api/v1/auth/sessions`; with `?revoke_tokens=true` it revokes the account's API
  tokens too, with `?end_edit_links=true` it ends the edit links of its texts, as a password reset does on request) and a role change. At most `STUFFCLOUD_SESSION_MAX_PER_USER` sessions per account (default 10):
  a login beyond it ends the oldest. Expired sessions and tokens are purged every 10 minutes.
  The owner lists the own sessions (`GET /api/v1/account/sessions`: a random id, since when, last used to the minute, password, passkey or provider,
  whether it is this one; no browser and no address) and ends one with a step-up (`DELETE /api/v1/account/sessions/{id}`). An admin ends all of a
  person without disabling the account (`DELETE /api/v1/admin/users/{login}/sessions`, same options as "logout everywhere"; #512, ADR 0075).
  A session, invitation, reset link, sign-in challenge or open set-up of an authenticator app that begins more than 60 seconds ahead
  of the clock is over (ADR 0005, addendum of 2026-12-25).
  The client gets the CSRF token from `GET /api/v1/auth/session` and sends
  it as `X-CSRF-Token`; requests with a well-formed `Authorization: Bearer` header (tokens) are
  not cookie authenticated and skip these checks; `Authorization: EditLink` (the edit link of a text, ADR 0069) and
  `Authorization: SiteKey` (the key of a site without an account, ADR 0083) are not cookie authenticated either, but keep them; any other `Authorization` scheme is ignored
  (the request is handled as if it had none), and a malformed `Bearer` one is refused with 401 (ADR 0005,
  addenda A-02 and #134). API tokens for the CLI and automation (hashed at
  rest, scoped incl. admin scopes, revocable; A-08, ADR 0023) and service accounts without
  interactive login (section 10.4).
- E-mail is **optional** infrastructure (SMTP configurable, A-10, ADR 0015). Without SMTP:
  no reminders, no self-service reset; an admin resets instead, and nothing else changes. The
  settings group `smtp` (`/api/v1/settings/smtp`) holds the host, port, security (`starttls`, `tls`,
  or `none` for a local mail catcher, never with a login), the username, the password as a
  reference to deployment configuration (`{"ref": "STUFFCLOUD_SECRET_SMTP"}`) or a write-only
  value (section 10.2) and the sender. Writing
  the group (`PUT`, `DELETE`) needs a browser session with a fresh step-up, never an API token: it
  decides where every reset link goes (#320, ADR 0026). Mail
  is plain text in German or English, with no remote image and no tracking. A reset mail is queued in
  memory (never stored with a token in it); a notice about a change of a way to log in waits in the
  database until it is sent or given up (ADR 0042, ADR 0046). Both are retried after 15 seconds, 1, 5 and 15
  minutes, and logged without any address, name or token. The dev stack's Mailpit catches it.

## 7. Toolbox

Each tool is a **module with a manifest** (id, category, i18n keys for name, description
and search keywords, sticker, lazy-loaded entry, `runsIn: client|server`, required browser
capabilities, size budget; ADR 0012). The registry builds navigation, search and routes from the
manifests, and a manifest that breaks the schema fails the build. Tools can be switched off,
for a build in `tools.config.json` and by an admin in the settings group `tools` (`disabled`: a list of ids, public `GET`,
`admin:settings:write` to change it; ADR 0038). Both only take tools away, and the app never waits for the setting: it
draws with the last answer it knows and asks once after that. All v1 tools run **client-side**; nothing is
uploaded: the schema requires `fileContent: "stays-in-browser"` and refuses `runsIn: "server"`.

Library candidates (license must be verified per version before adoption):

| Area | Tool | Candidate libraries |
|---|---|---|
| PDF | merge, split, rotate/delete/reorder pages | pdf-lib, pdf.js (ADR 0013) |
| PDF | images to PDF, PDF to images | pdf-lib (JPEG as it is, other formats decoded by the browser), pdf.js; the browser's own encoders for PNG/JPEG/WebP (no new dependency; ADR 0013 addendum, T-11) |
| PDF | set/remove password | qpdf 12.2 as WASM (`@neslinesli93/qpdf-wasm`, Apache-2.0 inside an ISC wrapper): AES-256, owner password and rights, read-back check of every file written; loads lazily with progress (ADR 0018, T-12) |
| PDF | view/edit/strip metadata | pdf-lib in place (Info dictionary, XMP rewritten to match, strip removes every unreachable object); XMP read with the converter's XML reader (ADR 0018, T-12) |
| PDF | compress | **light method, measured in spike T-13 (ADR 0022)**: in a worker, every JPEG or raw RGB/grey picture is shrunk to the preset's resolution (low 220, medium 150, high 100 dpi, found from the page descriptions) and saved again as a JPEG with the browser's encoder (a grey one with a profile with a small encoder of the tool, which browsers lack), only when clearly smaller and above a PSNR floor; the file is written with pdf-lib object streams; no download. qpdf adds under one point, Ghostscript WASM (AGPL, 10.7 MiB gzip) is measured and not shipped |
| Image | resize, crop, rotate | the browser decodes (`createImageBitmap`) and saves (`OffscreenCanvas`) in a worker; own pixel code for turn, flip, crop and the resize (area average down, Catmull-Rom up); no dependency (ADR 0019, T-14). Convert and compress: see the next row (ADR 0021); wasm-vips was not adopted |
| Image | convert PNG/JPG/WebP/AVIF, compress, strip EXIF | the browser decodes and saves PNG, JPEG and WebP in a worker; **AVIF output** (`@jsquash/avif`, libaom, lazily loaded) and **lossless PNG optimisation** (`@jsquash/oxipng`) as WebAssembly because measurement showed a clear gain; MozJPEG and libwebp not adopted (no gain on the test set). Metadata is removed by construction (pixels only) plus a filter per format for what the browsers' encoders add, proven by an independent reader in tests (ADR 0021, T-15). Author and copyright notice are kept when the visitor asks (off by default), as text in a new EXIF block in all four formats; a colour profile is not, because the saved pixels are sRGB (ADR 0029) |
| Image | background removal, pixel-art filter | **two tools** (ADR 0024, T-16). Background removal: **U²-Netp** (Apache-2.0 weights, 4.6 MB) through ONNX Runtime Web (MIT, WebAssembly, one thread), fetched by the worker at the first cut from our own origin (19.4 MB, 7.7 MiB gzip), cached by the service worker, transparent PNG out; **BiRefNet-lite** (MIT, 114 MB) was measured and does not run in the single-thread runtime, so the opt-in is a follow-up (#298). Pixel-art filter: own code, deterministic (area-average grid, median-cut palette, ordered or Floyd-Steinberg dithering). Not used: `@imgly/background-removal` (GPL/AGPL, commercial dual license), MODNet (conflicting license statements). Exact weights are re-checked at adoption |
| Convert | JSON / YAML / XML | `yaml` (ISC, no dependencies; `js-yaml` needs `argparse`, license Python-2.0/PSF-2.0, which the policy does not allow); own JSON reader (positions, JSON5, exact numbers) and own XML reader/writer without DTDs or entities, run in a worker that is stopped on a timeout (T-17) |
| Convert | Base64 encode/decode | own codec (RFC 4648: both alphabets, padding, line breaks, data URIs, error positions); files in a worker (no dependency; T-17) |
| Convert | colour picker + formats, contrast, palette from an image | own small functions (no dependency; T-18) |
| Convert | unit converter | own unit tables (no dependency; T-18) |
| Parse | CRON expression | own parser, explainer (de/en) and next-run search; time zones through `Intl` (no dependency; T-19) |
| Parse | user-agent | own rules, tested on a corpus of real strings (no dependency; T-19; `ua-parser-js` v2 is AGPL) |
| Network | subnet calculator (IPv4 and IPv6: details, split, summarise, contains, IPv4-mapped) | own implementation on `BigInt`, no dependency (T-20) |
| Network | MAC address (formats, unicast/multicast and universal/local bits, OUI prefix; vendor names only from IEEE CSV lists the visitor loads) | own code; **no bundled IEEE data**, because IEEE publishes no licence for it (SF17); the lists are read in a worker and never leave the browser. A bundled snapshot with a CI refresh is deferred (T-20, #25) |
| Text | lorem ipsum, UUID (v4/v7) | own word list; `crypto.getRandomValues` only, version 7 counts up inside a millisecond so UUIDs sort in the order they were made (no dependency; T-21) |
| Text | QR code (text/URL, Wi-Fi, vCard; PNG and SVG) | `uqr` (MIT, encoder) and `jsQR` (Apache-2.0, reader for the scan test); own PNG writer; stuffcloud style at level H with an automatic scan test (T-21) |
| Text | diff viewer | jsdiff (`diff`, BSD-3-Clause) in a worker with a time limit, lines or words, side by side or inline (T-21) |
| Text | text manipulation (case, sort, dedupe, trim, number, find/replace, slugify, count) | own small functions in a worker with a time limit (no dependency; T-21) |
| Extra | hash/checksum, password generator | WebCrypto (text); files hashed piece by piece by own incremental SHA-1/2 in a worker; `crypto.getRandomValues` (no dependency; T-22) |
| Extra | regex tester, URL encode/decode, JWT decoder, timestamp converter | native: the regex runs in a worker that is stopped on a timeout; the JWT signature check uses WebCrypto and a pasted key (no dependency; T-22) |
| Extra | Markdown preview, JSON formatter/validator, SQL formatter | `marked` + `DOMPurify` (MIT, MPL-2.0 or Apache-2.0): the sanitised result is parsed in an inert document and never loads a picture from the internet; own JSON reader; own SQL formatter (`sql-formatter` needs `argparse`, license Python-2.0, not allowed in a production tree) with a dialect choice for quotes, comments and parameters (T-23) |

Rules
- Large WASM/ML assets load only when the tool opens, are self-hosted, and show
  progress. A size budget per tool is documented in its manifest.
- Heavy work runs in Web Workers through the shared worker pool (progress and cancel built in);
  cancelling stops the worker. New tools start from `pnpm new-tool <id>`.
- Files never leave the browser for client-side tools. The UI says so.
- Tools may work offline once loaded: the service worker `/sw.js` precaches the shell and caches every tool
  a visitor has used (cache per build, never the API, only same-origin `GET`s; ADR 0017).
- PDF page tools (merge, split, edit pages) write a new document from the chosen pages: a deleted
  page is gone from the file, bookmarks, form fields and document metadata are not carried over, and
  one operation takes at most 400 MiB of files and 10 000 pages (memory guard, ADR 0013).
- The password tool never writes a file it has not read back (AES-256 revision 6, the open password asked for, the chosen rights); removing a password also removes the restrictions, with the open password, the owner password or, for a file that opens freely, with none (ADR 0018 addendum); a lost password cannot be recovered (ADR 0018). The metadata tool edits a file in place and says what it does not touch (signatures, picture metadata).

## 8. Hosting engine

### 8.1 Input modes
1. **Text upload**: plain text with syntax highlighting; Markdown rendered through
   a sanitiser (no raw HTML); **multiple files per paste**; raw link per file.
   Editing is selectable per paste: *anyone with the edit link* or *only the
   logged-in creator*. Anonymous pastes use a secret edit token shown once.
   Only the creator can, until they make an edit link: `POST`/`DELETE .../{name}/text/edit-link`, page `/account/texts`. It is shown once, stored hashed, and can be replaced and
   withdrawn. Whoever has it reads and saves title and files at `/edit` (`GET`/`PUT /api/v1/edit-link/text`) while the text is online, and nothing else ([ADR 0069](adr/0069-edit-links-of-texts.md)).
   The server writes the page when the text is saved: one page with everything, without scripts and without
   anything from elsewhere ([ADR 0064](adr/0064-the-page-of-a-text.md)). At most 50 files, 1 MB a file and 2 MB a text by default; the admin can
   allow less, or more up to 200 files and 10 MB (settings group `texts`: `max_files`, `file_kilobytes`, `text_kilobytes`, `pictures`). A picture in Markdown is a link, unless the admin allows pictures (on at first) and the
   owner wants them for this text (off at first): it is loaded from its own server, which learns the network address of every reader ([ADR 0068](adr/0068-pictures-in-texts.md)).
   A text is a site with one request for its whole version, `GET`/`PUT .../{name}/text`, and an update of the renderer writes its page again
   ([ADR 0067](adr/0067-texts-as-sites.md)). Only an account can send one. Only its owner changes it, and whoever has the edit link that the owner made.
   A text can become a site with files (`POST .../{name}/text/to-files`: its raw files are the files then) and a site with files a text (`PUT .../{name}/text?replace_files=true`). Name, visibility, password and end stay, the old content is
   served until the new one is published, and the edit link ends with the text. A file that is more than plain text afterwards needs a yes to that very text ([ADR 0071](adr/0071-converting-texts-and-files.md)).
2. **Code upload**: individual files or folders by drag and drop or a dialog (the browser
   bundles them, page `/account/upload`); CLI/API deploy (`stuffcloud deploy ./dist`). `index.html`
   required at the top of an archive; a version of single files needs none. A whole folder comes as one ZIP archive
   (`POST /api/v1/sites/{domain}/{name}/archive`, [ADR 0065](adr/0065-a-site-from-an-archive.md)): it is unpacked while it
   arrives, and becomes a whole new version or none. How many times its size may come out of an archive, and how many are unpacked at once in all and for
   an account, are settings with fixed bounds (group `archives`: `ratio`, `at_once`, `at_once_per_account`). TAR is not read. Server-side hardening: path normalisation, no symlinks, size and
   file-count limits, MIME allow/deny list. Every file name passes `SafeRelPath`
   (`crates/core/src/path.rs`) before anything touches the disk: relative,
   `/`-separated, NFC-normalised; no `.`/`..`/empty components, no hidden
   components (this also keeps `.well-known/` and thus ACME HTTP-01 out of user
   sites), no backslashes or Windows-reserved characters, no control, invisible or
   bidirectional characters, no Windows device names, at most 1024 bytes, 255 per
   component and 32 levels. An archive with an entry that breaks one of these rules, or is a
   link, a device, a duplicate or encrypted, is refused as a whole, and the answer names the entry. What systems add by
   themselves (`__MACOSX/`, `.DS_Store`, `Thumbs.db`, ...) and `.nojekyll`, `.gitkeep` and `.gitignore` are left out, and the answer says so.
3. **Drag-and-drop builder**: GrapesJS (BSD-3), **multi-page** sites; the project
   is saved per account and re-editable; publishing exports a static site.
4. **Templates**: link-in-bio / business card, invitation / event page,
   documentation page rendered from Markdown, under-construction pixel-art page.
   Templates are plain static sites with a small set of replaceable fields.

### 8.2 Lifetime
- Presets: 1 hour, 1 day, 7 days, 30 days. Custom date up to a configurable maximum (365 days). Settings group `lifetimes`:
  `default_lifetime`, `max_days`, `grace_days`.
- **Permanent**: accounts only.
- The app looks for what is over once a minute. A new version that nobody has touched for 7 days is dropped, and so is a site that was never published and has
  no version. Until then a new version counts for the storage of its account; the owner sees it with the site and can drop it at any time ([ADR 0057](adr/0057-hosting-in-the-running-app.md)).
- Extendable; with SMTP, a reminder is sent before expiry.
- Expired sites are unpublished immediately and deleted after a short grace period (7 days). Until then a new end brings them back.
- States: `draft`, `published`, `expired`, `unpublished` (taken offline by somebody). Only a published site is served, and it stays
  served while a new version is on its way. A wrong clock deletes nothing for good, and nothing is deleted while its account is
  disabled or its zone switched off, or while the account may not host there any more ([ADR 0056](adr/0056-the-life-of-a-site.md)).
- **An owner who loses the right to host** (the zone lets others host, or the account has another role): the site stays online for
  7 more days and then goes offline, and nothing is deleted. `meta.hosting_lost` says since when, until when and why, and the owner gets one mail
  if a mailer is set up. With the right it is online again. The 7 days are used up once: they start anew only after 7 days with the right. While
  the app is not running nothing goes offline; the next start does it first ([ADR 0078](adr/0078-sites-without-the-right-to-host.md)).

### 8.3 Access options per site
- Zone choice (within the zone's "who may host" setting) and visibility per site
  (`internal` or `public`); public needs an account and a zone with public sites enabled
  (section 5.3).
- Optional password (server-checked by `edge`, hashed; a cookie for this site and this password, for 12 hours). Wrong
  passwords slow a visitor down and never lock anybody out ([ADR 0060](adr/0060-the-edge-process-and-its-file.md)). The owner sets, changes
  and removes it; each new one ends old access. When the answer says that a change is done, it holds for every visitor; until then, and after `503 still-served`, the site may be served as it was before (each step in between closes it, none opens it; [ADR 0063](adr/0063-the-password-of-a-site.md)).
- Unlisted by default: unguessable name, `X-Robots-Tag: noindex`.
- **Burn after reading** (view once), for text pastes only; enforced by `edge`. The site shows a page that asks. Only its form reads the text, so a program that makes a preview does not. The first one gets it, also while `app` is
  stopped, and it counts as read before its first byte is sent. No path leads to its files, it has no edit link, and with a password that comes first. The owner sees when it was read and nothing about who; the content is off the disk about
  two minutes later. After a restore from a backup nobody gets the unread texts until the operator says what they are: visitors see that the text is locked at the moment, and nothing is deleted before that ([ADR 0074](adr/0074-a-text-that-can-be-read-once.md)).

### 8.4 Quotas (admin-adjustable defaults)
| | Anonymous | Account |
|---|---|---|
| Size per site | 10 MB (group `anonymous-sites`: `site_megabytes`) | 200 MB (`site_megabytes`) |
| Files per site | 100 (`site_files`) | 5 000 (`site_files`) |
| Directories per site | 100 (`site_folders`) | 5 000 (`site_folders`) |
| Total storage | 1 GB for all of them together (`storage_megabytes`) | 5 GB (`storage_megabytes`) |
| Number of sites, with the names held after a deletion | 100 for all of them together (`sites`) | 100 (`sites_per_account`) |
| JavaScript in site | no | yes |
| Lifetime | 30 days from the first publish at most (`max_days`) | up to permanent |

The limits of accounts are the settings group `quotas`; 1 MB is 1 000 000 bytes. An admin can give one account more or less of each
(`/admin/users/{login}/limits`, ADR 0053 and 0061). A change holds at once and deletes nothing: an account above a limit keeps what it has and adds nothing. New versions count until they are published or dropped. In the total
storage every file and every directory counts 4 096 bytes on top of its content, so empty files are not free. The
limits of sites without an account are the settings group `anonymous-sites`, and those of accounts do not count for them. A deleted one that an open report is about still counts in their number. One that is never published is deleted after a day, and one that is over a day after its end ([ADR 0083](adr/0083-sites-without-an-account.md)).

Rate limits per IP (in memory, not persisted) and per account. An account makes 20 sites at once, then one a minute. Its other changes
of sites have a pace too (300 at once, then 2 a minute), and so have its files and directories (90 000 at once, then 10 a second). An archive begins when one file could be sent and is not stopped
by this pace; what it takes beyond it has to be made up for before the next file or archive (ADR 0057). What comes through the edit links of its texts does not count for it. Taking a site offline, deleting it and dropping a version never wait. 32 uploads run at once, 4 for
one account; one that sends nothing for 30 seconds, less than 8 KiB a second after the first minute, or for longer than an hour ends. 16 other requests that use the store (list files, remove one, start or publish a version)
run at once, 4 for one account; lists of files come in pages (ADR 0057). Without an account a line (IPv4 address, /56 of IPv6) makes 5 sites and then one in ten minutes, 60 changes and then 2 a minute, and sends 1 000 files and then one a second; a network has 30, 300 and
10 000. All of these clients together have 8 of the places for uploads and 4 of the others (ADR 0083).

### 8.5 Sandbox and isolation (static-only)
- No server-side execution of user content. Files are served as static by Caddy.
- Each site has its own origin. Sites may share a registrable domain with the app and
  with each other; the app is protected by the cookie, `Origin` and CSRF rules of
  section 5.5, not by a domain boundary. Cookies that other services set for a whole
  zone (`Domain=.<zone>`) reach every site on it, which is why zones with such services
  should allow only trusted accounts (section 5.2).
- Response headers on sites: strict `Content-Security-Policy` (anonymous: no
  scripts; accounts: scripts allowed, with `form-action` and `frame-ancestors`
  restricted by default), `X-Content-Type-Options: nosniff`, `Referrer-Policy`,
  `Cross-Origin-Opener-Policy`; no cookies set by the platform except the optional
  site-password cookie. The exact header sets, the content-type table and the threat model
  are in [`docs/security/hosting.md`](security/hosting.md) (H-01, approved 2026-12-23).
- Sites of accounts may load from any HTTPS source but send only to their own origin, and no
  site can register a service worker ([ADR 0032](adr/0032-account-sites-load-anywhere-send-home.md)).
- User-provided HTML is never rendered inside the app origin; previews use a
  sandboxed iframe from the site origin.
- Executables and dangerous types are refused or served as download only.
  Accounts: programs are download only; anonymous users cannot upload them.
- Phishing mitigation: interstitial before public sites (per zone, on by default, without a
  cookie), a report page on every site, fast takedown.

### 8.6 Abuse handling
- Report page at the fixed path `/.stuffcloud/report` of every hosted site, linked from the
  interstitial and the other platform pages, never injected into the site's own files
  (rate-limited, no login needed); the report is received by `edge` and queued for the moderators in `app`.
- Moderator queue ([ADR 0084](adr/0084-moderation-and-blocklist.md)): close the reports with a note, delete the site, disable the account of its owner, or take the site down, which **blocks** it: it stays offline, whatever its
  owner does, until a moderator releases it, and nobody gets its name for 90 days when it is deleted ([ADR 0082](adr/0082-reports-about-sites.md)).
- The owner of a blocked site sees that and a message of the moderator, and can write one appeal for each block, which moderators read with the case. Who cannot log in, or has no account, writes to the abuse contact.
- Blocklist of content hashes, patterns for paths and texts, compared with every version before it goes online, whatever way it came. The files of a site that is taken down go on it by themselves. Its limits are the settings group `blocklist`.
- Open (#55): a preview of a site for moderators.
- Abuse contact and legal pages are configuration for public instances.
- Optional scanner integration is a later phase.

## 9. Data model (sketch)

`users` (login name, kind `person`/`service`, role, when it was disabled, since when it logs in through the provider only, when the provider last vouched for it), `credentials` (password/TOTP), `passkeys` (credential id, public key, counter, user handle, relying party id, name), `oidc_identities`,
`recovery_codes` (hashes), `sessions` (token and CSRF token as hashes, a random public id, timestamps, the way of the login),
`invitations` and `password_resets` (token hashes, expiry, single use),
`api_tokens` (owner, name, scopes, expiry), `sites` (id, owner?, zone, name, kind, state, expires_at, visibility,
password_hash?, usage), `site_drafts` (the version on its way in), `site_removals` (files that have to go),
`site_name_holds` (chosen names of deleted sites), `site_files`, `site_texts` (what is a text, whether it can be read once and when it was), `site_edit_links`
(hash of the secret of an edit link), `site_keys` (hash of the key of a site without an account), `builder_projects`, `report_cases` (what was reported about one site until somebody dealt with it), `site_reports`, `site_blocks` (sites that a moderator took down, what is said about that and the appeal), `judged_sites` (sites whose files have to be read for the blocklist), `blocklist`, `zones` (domain,
sub-level?, enabled, hosting roles, anonymous allowed, public allowed, interstitial,
DNS provider reference), `zone_reserved_names`, `zone_hosters` (allow-list of accounts),
`settings`, `secrets` (write-only secret values, AEAD ciphertext only; section 10.2),
`audit_log` (resource changes and security events, the value before and after a change of a role or
state, internal ids only, no IP addresses). Every configurable row has a natural key and an ETag (section
10.2). Versioned migrations; SQLite WAL with `synchronous = FULL` (ADR 0001); a `StorageBackend`
interface (`put/get/delete/list/usage/stat`, and `publish/unpublish` of whole trees): a site lies in
`<root>/<site base>/<name>/` and is replaced as a whole ([ADR 0048](adr/0048-filesystem-storage.md)).

## 10. API and CLI

Decided in [ADR 0010](adr/0010-api-first-and-configuration-as-code.md) (issue #116, owner
answer to SF9): stuffcloud is fully operable without the web UI, and the whole instance
configuration can be managed as code.

### 10.1 API-first
- REST + JSON under `/api/v1`. The OpenAPI document is generated from the Rust handlers
  (`utoipa`); the frontend's typed client is generated from it
  (`openapi-typescript` + `openapi-fetch`); the document is committed as
  `docs/api/openapi.json`, and CI (job `openapi`) regenerates both and fails on a
  diff. Request bodies are deserialised into strict types
  (`deny_unknown_fields`) and then parsed into `core` types at the boundary.
- **No UI-only features.** The web UI uses only the generated client. Every action the UI
  offers on the instance has an API endpoint and a CLI command, added in the same pull
  request with tests (CLAUDE.md, "API-first"). Exceptions are only steps that need a browser
  by nature (WebAuthn ceremony, OIDC redirect); the CLI covers the actions around them.
  Client-side tools are not instance operations; their admin toggles are settings.
- `/api/v1` changes only additively; a breaking change needs `/api/v2`. Once a release
  contains the API, CI fails on a breaking change against the last release's OpenAPI
  document.
- From the internet only the tunnel listener is reachable: delivery of public sites
  (Caddy) and their `edge` routes (section 4). The API lives on the app address (LAN
  listener only), so automation runs from the LAN.

### 10.2 Resources and write semantics
- Every configurable object is a resource with a stable natural key: zone by domain, site by
  zone and name, user by login name, passkey by account and id, role by name (the four roles are read-only),
  token by owner and name, blocklist entry by hash or pattern, settings
  groups by name (`signup`, `second-factor`, `oidc`, `provider-only`, `smtp`, `quotas`, `lifetimes`, `texts`, `archives`, `anonymous-sites`, `blocklist`, `tools`, `reserved-names`, `legal`,
  `appearance`).
  Keys are immutable (a rename is an explicit action); internal IDs are returned but never
  needed.
- `PUT /api/v1/<collection>/<key>` creates or replaces with the full writable shape and is
  idempotent; the response says `created`, `updated` or `unchanged`, and an unchanged write
  changes nothing, not even a timestamp.
- `GET` returns exactly the writable shape plus a read-only `meta` object (ID, ETag,
  timestamps, derived values); `PUT` ignores `meta` and refuses any other unknown field.
- Actions that are not state (invite, reset, extend, rotate, take down, handle a report) are
  `POST` actions on the resource. `DELETE` of a missing resource is `404`.
- A site (`/api/v1/sites/{domain}/{name}`) has one writable field, the visibility. Its end (`lifetime`), its `password` (write-only), `take-down`, `put-up`, a new version, its
  files and `publish` are actions below it; `POST /api/v1/sites` draws the name. A file is the body of a `PUT` with its `Content-Length`.
  A text (`.../{name}/text`, ADR 0067) is a resource of its own with title and files and an `ETag` that is not that of the site.
  `.../{name}/text/to-files` turns it into a site with files (ADR 0071).
  `/api/v1/hosting` says what the caller can do where. Admins act on the sites of everybody by id (`/api/v1/admin/sites`, `admin:zones`).
- Every resource has a strong `ETag`; `PUT` and `DELETE` accept `If-Match` (`412` on a
  mismatch) and `If-None-Match: *` (create only). The web UI always sends `If-Match`.
- Every write accepts `?dry_run=true`: authentication, authorisation and validation run, the
  response carries a field-level diff, nothing changes.
- A settings group can carry the mark "managed as code" (ADR 0010 addendum): `PUT ...?managed=true|false` sets
  or clears it, any other write keeps it, `meta.managed` shows it. The UI warns before an edit; nothing is
  refused because of it, so it locks nobody out.
- What a body costs in memory is bounded (ADR 0010 addendum, #532): about its length and 2 MB, up to 24 times its length for one long text
  where a list or a number belongs. Each route has a limit for its bytes
  (`docs/api/permissions.md`), a document has at most 5000 values, and what is ignored or refused is never built. A member that is
  there twice is an error.
- Errors are RFC 9457 problem details with a stable `type` and every invalid field at once
  (JSON Pointer per field); the types are documented in `docs/api/problems.md`.
- Secrets are never *returned* by the API. A settings field that needs one (OIDC client secret,
  SMTP password) takes either a **reference** to deployment configuration (the name of an
  environment variable or secret file, prefix `STUFFCLOUD_SECRET_`) or a **write-only value**
  (owner answer SF12, ADR 0010 addendum "write-only secrets"); `GET` shows only that a value is
  stored (`{"stored": true}`). A value is stored AEAD-encrypted (XChaCha20-Poly1305) in the
  database under a key that exists only in deployment configuration (`STUFFCLOUD_SECRETS_KEY_FILE`,
  rotation with `secrets rewrap`); without a key write-only values are disabled and references
  still work. A secret never appears in plain text in the database, the audit log, an export,
  `plan` or dry-run output, logs or errors, and a value is refused in a declarative file. The
  DNS-01 credentials of a zone stay a reference (the proxy reads them at boot). Token secrets are
  the only secrets the API returns, once. Implemented for the SMTP password
  ([#152](https://github.com/Mozra-the-great/stuffcloud/issues/152)): `GET /api/v1/admin/secrets`
  (`secrets status`) says whether a value can be stored, how many secrets are under which key and
  which are unavailable and why; `POST /api/v1/admin/secrets/rewrap` (`secrets rewrap`) encrypts
  all of them under the active key, the TOTP secrets of accounts (#350) included, and counts the ones
  that do not open. A stored password is authenticated with the host, the port and the security it was
  entered for, so a server changed in the database does not get it (#366). Setting, replacing and clearing one is a write of its group.

### 10.3 Zones and settings as resources
- A zone resource carries the policy of section 5.2: `domain` (key), `sub_level`, `enabled`,
  `hosting_roles`, `hosting_accounts`, `anonymous_hosting`, `public_sites`, `reserved_names`,
  `interstitial`, `dns_provider` (a reference). The app address's label inside a site base is
  derived and shown in `meta`, like the site bases of other zones inside this one. The routes are `/api/v1/zones` and
  `/api/v1/zones/{domain}`, with `admin:zones:read` and `admin:zones:write`; no step-up, so automation can write them.
- A write that would strand sites is refused with a problem detail listing them, so a plan
  shows it first: changing `sub_level` of a zone with sites, switching `public_sites` off
  while public sites exist, reserving a name in use (in the zone or in the instance-wide list), a zone whose site base is
  the address of a site or lies below one, and deleting a zone or a service account with sites. Disabling a zone is allowed.
  A dry run gives the same list, so `admin:zones:write` shows up to 100 addresses of sites at a time, and so does
  `admin:settings:write` with a dry run on the settings group `reserved-names`. The host commands
  write without `If-Match`: they replace what is there.
- `/api/v1/zones/{domain}/held-names` lists the names held after a deletion, `DELETE .../held-names/{name}` releases one
  (`stuffcloud-app zone held-names|release-name`). The list has the login names of the last owners, so `admin:zones:read` shows those. A zone may take a held name as its site base; the answer has it as `held_name`.
- `hosting_accounts` names existing accounts; `null` leaves the decision to the roles, an empty list lets nobody host. An
  account that is deleted leaves the lists. The lists are sets: another order is no change.
- A site's visibility is a field of the site resource and passes the same `core` policy as
  in the UI; anonymous sites stay internal (section 5.3).
- Instance-wide settings (sign-up mode, who needs a second factor, OIDC, how long an account that logs in through the provider only can be used, SMTP, quota defaults, lifetimes of sites, limits and pictures of texts, limits of archives, tool toggles, reserved
  names, legal and abuse contact) are the settings groups of section 10.2.

### 10.4 Tokens and service accounts
- Token scopes are `<area>:<read|write>`: `sites`, `account`, `tokens`, and the admin areas
  `admin:zones`, `admin:users`, `admin:settings`, `admin:blocklist`, `admin:tokens`, `admin:audit`,
  `moderation`.
- What a token may do is the intersection of its scopes and its owner's role; it never
  exceeds the owner, and admin scopes stop working when the owner loses the admin role. A
  token can create tokens only with a subset of its own scopes. The role is the one stored when
  the token's write runs, read in the same transaction; lowering an account's role revokes every
  token its tokens made beyond what they may do under the new role, with what those made, also
  for other accounts (#320, ADR 0025 addendum). Admin-scoped tokens have an
  expiry (maximum set by the admin).
- **Service accounts** (user kind `service`) have no password, passkey or interactive login,
  only tokens; automation uses them. No automation path needs a browser login.
- Since A-08 (ADR 0023): a secret is `sct_` and 64 hex digits of 32 random bytes; the database
  keeps its SHA-256 and the visible prefix (`sct_` and 8 hex digits), never the secret, which is
  shown once (create, rotate). Every request looks the token up (no cache), so a revoked,
  rotated or expired token fails at once with 401; `last_used_at` is written at most once a
  minute. Tokens are resources keyed by owner and name: `/api/v1/tokens/{name}` (own; `PUT`
  creates or changes, `POST .../rotate`, `DELETE` revokes, at most 100 live ones per account) and
  `/api/v1/admin/users/{login}/tokens/{name}` plus `GET /api/v1/admin/tokens` (`admin:tokens:*`;
  admins issue only service accounts' tokens). Creating, changing and rotating need a fresh
  step-up from a browser session (`Requirement::Issue`); a token passes with the scope and
  never satisfies a step-up. The admin maximum is the settings group `tokens`
  (`/api/v1/settings/tokens`, `admin_max_days`, 1 to 365, default 90, public to read). Each
  token has a pace of 10 requests a second, up to 300 at once (429 beyond). Service accounts are
  `/api/v1/admin/service-accounts/{login}` (`admin:users:*`, the writable shape is the role; a `PUT` needs a step-up from a
  browser session like the write of a token, because a higher role wakes tokens, ADR 0046; the answer to a new role names
  the tokens it revokes, `affected_tokens`, and those that get scopes back, `woken_tokens`, each with an audit row `token.woken`);
  deleting one revokes its tokens and is refused while it has sites, with the list of them (`stranded-sites`, ADR 0052). Persons are `/api/v1/admin/users/{login}` (ADR 0033; the writable
  shape is the role and the state; `PUT` never creates one, `DELETE` deletes the account with its data, ADR 0045).
- Provenance (#299, ADR 0023 addendum): a token made by a token records it (`meta.issued_by`, the
  issuer's `meta.id`); revoking or rotating the issuer, or narrowing it below what a child holds
  (fewer scopes, an earlier expiry), revokes the children and what they made, and the answer
  lists them (`cascaded`); so does a create, for live tokens that an expired one of the account had
  made and that go with it. `DELETE /api/v1/tokens` and `DELETE /api/v1/admin/users/{login}/tokens`
  revoke every token of an account with what they made (`tokens:write`, `admin:tokens:write`;
  `stuffcloud-app token revoke-all <login>`). Every write of the token and admin areas is
  audited with the account and the credential: `user:<id>/session` or `user:<id>/token:<id>`.
  A token changes or rotates only itself and the tokens it made (403 otherwise, also through the
  admin routes), and only while it still has the secret its request carried and the write lies
  within it as it is then (401 when it was revoked, rotated or expired meanwhile; #317, ADR 0025
  addendum). It may revoke every token of its account, also a broader one (it takes access away
  and gives none).
- Limits and failures (#300, #306, ADR 0023 addendum): a client address that sends more than 20
  tokens that are no live ones waits (429, up to a minute), but never the live tokens behind the
  same address, nor a token this server has just made; when the table of paces is full, the tokens
  without a place share one pace; an account never has more than 100 rows, expired ones included
  (#337); a
  stored scope the running version does not know grants nothing and does not break the list; a
  failed write of `last_used_at` does not refuse the token.

### 10.5 CLI
- The `cli` crate: one static binary per platform, using the same `core` types (and the same
  path checks) as the server. It covers every API operation: `deploy`, `site
  list|get|put|rm|extend`, `token`, `account`, and `admin
  zone|user|role|token|settings|blocklist ...`. A test fails for an OpenAPI operation without
  a CLI command (listed exceptions with a reason).
- `--output json|yaml|table`, `--dry-run` for writes; reads `STUFFCLOUD_URL`,
  `STUFFCLOUD_TOKEN` or `STUFFCLOUD_TOKEN_FILE`, and an optional CA file.
- Exit codes: `0` success, `1` error, `2` changes present (with `--detailed-exitcode`), `3`
  precondition failed (changed since read), `4` usage error.
- Until the `cli` crate exists (H-13), the app binary has host commands that work on the
  host's database as the operator: `stuffcloud-app token list|get|put|rotate|revoke|revoke-all` and
  `service-account list|get|put|delete` (A-08) cover every token and service-account
  operation with the API's JSON documents, and a test keeps them in step with the OpenAPI
  document; so do `user list|get|put|sign-in` and `reset-link` for the accounts of persons, `session list|end|end-all` for their sessions (#512) and
  `settings get|put|delete <group>` for every settings group (A-09, ADR 0038; `put --managed <true|false>` for the mark of section
  10.2), `zone list|get|put|delete` for the zones (H-02; a command that changes what is served warns when it does not know `STUFFCLOUD_ROUTES_DIR`), and `invitation list|create|revoke` for the invitations.
  `site list|get|take-down|delete` is for the sites of everybody (H-05; `list --hosting lost` shows those whose owners may not host them any more, ADR 0078), and so are `site set-password|remove-password` and `site set-edit-link|remove-edit-link` (ADR 0069); `site replace-keys` ends all access that was given for a password (ADR 0063), and `site settle-texts read|unread` says what the unread texts are that can be read once, after a restore or a lost file of `edge` (ADR 0074). It has no upload: the storage belongs to the running app, which also deletes
  the files after a command, and the API takes them from the host as from anywhere. `report list|get|handle|ban-owner`, `site-block list|get|put|remove` and `blocklist list|get|put|remove|remove-site` are what moderators do (#55, ADR 0082 and 0084), and `site appeal` notes the appeal of an owner.

### 10.6 Declarative configuration
- A configuration file (`stuffcloud.yaml`, YAML or JSON, with a `version` field) lists the
  desired resources in the API's writable shape; its JSON Schema is generated from the same
  types and published with each release. It never contains secret values or passwords (a secret
  is a reference, or `stored: true` for "owned by the UI or API"; a `value` is refused).
- `stuffcloud validate -f` checks it offline; `stuffcloud plan -f` prints the diff from
  server-side dry runs and changes nothing; `stuffcloud apply -f` writes in dependency order,
  each `PUT` with the `If-Match` of its own read (a concurrent change stops the run with exit
  code `3`). A second `apply` reports nothing changed. A failed run stops at the first error
  and is safe to re-run. It marks what it writes as managed as code (section 10.2). Resources not in the file are left alone unless `--prune` is given;
  the plan shows every deletion.

```yaml
version: 1
settings:
  signup: { mode: invite-only }
zones:
  - domain: example.com
    sub_level: web
    hosting_roles: [user, moderator, admin]
    anonymous_hosting: false
    public_sites: true
    reserved_names: [auth, vault]
    dns_provider: example-dns
```

### 10.7 Bootstrap
- The app address and all secrets come from environment variables, each also as a `_FILE`
  variant (section 11); so does the key for write-only secrets (`STUFFCLOUD_SECRETS_KEY_FILE`),
  which is optional.
- On the first start with an empty database the app creates the first admin (the local
  break-glass admin, section 6; since A-03) from `STUFFCLOUD_BOOTSTRAP_ADMIN_LOGIN`, `_EMAIL`
  (optional) and `_PASSWORD` or `_PASSWORD_FILE` (checked against the password policy), optionally a service
  account with an admin-scoped token whose secret the operator supplies in a file (stored
  hashed; `STUFFCLOUD_BOOTSTRAP_TOKEN_FILE`, with `_LOGIN` default `automation`, `_SCOPES`
  default every `<area>:write`, `_DAYS` default 90; checked like any other token, ADR 0023; the
  file is needed only for the first start, and the app warns when group or others can access it; the
  example secret of the documentation is refused, and a token that has it is revoked at the start,
  #337),
  and applies an optional bootstrap configuration file once (it may set the `tokens` group).
  Later starts ignore these inputs with a log line. Until the first start has succeeded, the token and
  service-account commands of the host write nothing: the database would no longer be empty (#348).
- The first-run setup in the UI uses the same API and is never the only path.

### 10.8 Ansible and OpenTofu
- An own Ansible collection (#119, when the API is stable) and an own OpenTofu provider (#120,
  only once the rest of the stack and the API are finished and stable), both on the public
  API only. Their repository location is decided when each is built; a separate repository
  is not assumed upfront.
- Until then Ansible uses the CLI (`apply`, `plan` for check mode) or plain HTTP against the
  idempotent `PUT`s; OpenTofu can use a generic REST provider.
- The operator's own deployment code stays in the operator's infrastructure repository.

## 11. Operations

- Docker Compose; configuration through environment variables; secrets from env or
  files (`_FILE` variants), never in the repo and never returned by the API; bootstrap without
  clicks (section 10.7).
- Optional write-only secrets (section 10.2, ADR 0010 addendum): `STUFFCLOUD_SECRETS_KEY_FILE`
  holds one or more `<id>:<base64 key>` lines (first = active); `stuffcloud-app secrets
  generate-key|status|rewrap` creates, inspects and rotates. Keep the key apart from the database
  backup: a backup holds only ciphertext, and old backups need the key they were written under.
  A lost key means the stored secrets must be entered again (after a look at the server they are sent
  to) and nobody can use an authenticator app until it is set up again, under a new key (recovery codes
  and `2fa-reset` work); without a key write-only secrets are off and TOTP secrets are plain text.
- Behind a reverse proxy the deployment sets `STUFFCLOUD_TRUSTED_PROXIES` to the proxy's
  address or network, so the login throttles see each client (the app warns when it is missing).
  Bootstrap secrets come from `_FILE` variables and leave the deployment after the first start.
- Containers: one static binary per service on a `distroless` (or `scratch`)
  base, no shell, non-root user, read-only root filesystem, all capabilities
  dropped, `no-new-privileges`; only the data directory and the directories of the sites are writable, and `edge`
  writes nothing but empty marks into the directory of `STUFFCLOUD_EDGE_MARKS_DIR` and reports into that of `STUFFCLOUD_EDGE_REPORTS_DIR`: it gets the directory of its own file read-only,
  and never the data directory (ADR 0060, ADR 0074, ADR 0082).
- Backups: a documented data directory (SQLite + site files) picked up by the
  homelab Restic job; temporary sites may be excluded. The database and the site files belong together: restore both from the same
  moment, or a site can show, and a copy of an account can have, files of another account (ADR 0058). Without a secrets key the database holds
  the TOTP secrets (ADR 0020) in clear, and so do backups from before the key: protect a backup like the database itself. On Unix the app creates the
  database file and its `-wal` and `-shm` with mode 0600 and tightens an older one (a umask of 022
  or a bind mount would otherwise leave them readable by every user of the host); at the start it
  logs a warning for each file that still is readable by group or others (a file of another
  owner, a mount without Unix modes). On Windows the rights come from the ACL of the data
  directory: grant it to the service account only. Keep a restored backup at 0600 too. The file for `edge` has mode 0640:
  `edge` runs as a user and with a group of its own, to which `app` gives this file and nothing else. It is no part of a backup, and after a restore of the whole server its keys are replaced ([EDGE.md](EDGE.md)). Built-in **per-user export**
  (the account data as one JSON document, or a ZIP archive with it and the files of the sites) and account deletion
  ([ADR 0045](adr/0045-export-and-deletion-of-an-account.md), [ADR 0058](adr/0058-the-copy-of-an-account-has-the-files-of-its-sites.md)); a deletion does not reach backups. While hosting is switched off, an account
  that has files of sites is not deleted, because nobody would delete them. What is stored about an account and for
  how long: [ACCOUNT-DATA.md](ACCOUNT-DATA.md).
- Hosting needs `STUFFCLOUD_SITES_DIR` (the files) and `STUFFCLOUD_ROUTES_DIR` (which sites are served), writable for `app` and read-only for Caddy. One
  process at a time uses the first. It must be neither `STUFFCLOUD_DATA_DIR` nor inside it nor around it (the start is refused): Caddy would get the database. The same holds for `STUFFCLOUD_ROUTES_DIR`, and between the two. Passwords for sites need `edge` and `STUFFCLOUD_EDGE_DIR`, a directory of its own apart from all of these, and texts that can be read once `STUFFCLOUD_EDGE_MARKS_DIR` too, and reports about sites `STUFFCLOUD_EDGE_REPORTS_DIR` ([EDGE.md](EDGE.md)). `STUFFCLOUD_SITES_RESERVE_MB`
  (default 1000) stays free on its disk: with less, uploads and new versions are answered with `503`, while publishing and deleting go on. With an open sign-up give the sites a disk
  of their own that has enough inodes, and see what ADR 0057 (addendum) says about the limits. A copy of it and of the database belong together: with an older database the app deletes no more than 10 unknown versions, and no
  unknown site. When the directory has no site although the database knows sites with files, the app does not use it and says so: probably a disk is not mounted. Do not back
  it up with hard links inside the store: the store refuses files that have two names (ADR 0057).
- The directory and the database have the same id (`.work/store-id`), and the app uses no other directory, also no empty one (ADR 0057, second addendum). When the log says that the
  directory is not the one of this database, first look whether the disk is mounted. Only when this directory is to be used all the same, for example a new disk after the
  old one was lost: delete the sites whose files are gone (`stuffcloud-app site delete <id>`), then make an empty file `hand-over` in `.work`, as the user of the app
  (`touch <directory>/.work/hand-over`). It must be a regular file, and it counts only when the ids differ. The hand-over is also right when the last site is gone and the log refuses an empty directory: files of deleted sites were still to be removed, and the
  app waits for the disk that has them. If that disk is lost, hand the empty directory over. The app takes the directory within a minute, removes the file and gives both a new id. Versions that are not in the directory are dropped then.
- Files of the sites ([ADR 0048](adr/0048-filesystem-storage.md)): only `app` writes below the root of the store, and nothing else
  belongs there, no backup and no directory of another program: the clean-up opens every directory whose name could be a site
  base, and one that it cannot read keeps it from deleting replaced versions. Never delete anything in `.work` by hand: drafts are
  there, and where the file system cannot swap two directories, also old versions of sites.
- A site that needs the operator (only where the file system cannot swap two directories). The store lists these sites itself
  (`FsStorage::unsettled()`); the app logs each as an error with `entry`, and `stuffcloud_site_storage_unsettled` counts them. Start from that list, not from what lies in `.work`: an
  old version there can be a leftover that the next clean-up deletes, next to a healthy site. For each site `<site base>/<name>`
  and its draft the list says one of these:
  - *In the way* (`in_the_way`): a publish was cut off, and something foreign stands where the old version has to go back. The site
    cannot be changed; what visitors get is whatever stands there, or nothing. Check that `.work/drafts/<draft>` exists. **If it does not,
    touch nothing**: then the publish has happened, and what stands in the place is the new, valid version. If it does, look with
    `ls -ld <site base> <site base>/<name>`: in the way is anything at the second path, or a first path that is no directory. Move that
    out of the store (`mv`; look at it before you delete it).
  - *Missing* (`missing`): the publish has happened, but the new version is gone; somebody took it away. The old one is kept in
    `.work/moved/<draft>/<site base>/<name>`. Move the new version back to its place, or remove the site in the app, which deletes
    the old one too.
  - Neither: the storage failed; the log of the clean-up says how. Repair the disk or the rights, and touch nothing in the store.

  The next clean-up, or a restart, does the rest. All other sites work meanwhile, unless the entry has no draft: then the store cannot read
  what is waiting, and changes no site until it can.
- Observability: `/healthz` (liveness), `/readyz` (database ready, and no site served that should not be), Prometheus metrics
  (`/metrics`, OpenMetrics, without a login: the shipped Caddy configuration forwards only `/api/*`, so do not publish the port of the app; for the storage of the sites `stuffcloud_site_storage_closed`, `stuffcloud_site_storage_unsettled`,
  `stuffcloud_site_removals_waiting` and `stuffcloud_site_removals_oldest_seconds`), structured logs **without IP
  addresses**, optional OpenTelemetry tracing, **Wazuh integration** via log
  decoders/rules for auth failures, takedowns and rate-limit hits.
- Slow clients and floods: the app has a limited number of connections and requests at once, with places of their own for the health check, for
  people who are logged in and for strangers; whoever has kept it waiting the longest makes room
  ([ADR 0070](adr/0070-limits-of-connections-and-slow-clients.md)). For operators: [CONNECTIONS.md](CONNECTIONS.md).
- Upgrades: versioned migrations, release notes in `CHANGELOG.md`,
  collected at the release from the fragments in `changelog.d/`.

## 12. Design and UX

- **kern is the design source** ([ADR 0016](adr/0016-kern-is-the-design-source.md)): the app follows
  kern's `code` theme and takes its tokens from kern's `--k-*`. `docs/design/` (mockups, tokens,
  page list, the design PDF) is a frozen reference from the November 2026 exploration to orient on,
  not a specification; there is no rebuild duty and no CI check on it.
- Reference: screenshots in `docs/reference-images/` (local only, git-ignored:
  third-party material). Observed traits: near-black background (about `#101012`),
  thin grid lines, large white type, flat saturated accent blocks (orange, red,
  yellow), pixel-art stickers and small animals, tiny scene animations.
- **Dark only.** Black background, white text; colour comes mainly from pixel-art
  animals, stickers and small animations, not from large UI chrome.
- Typography: **pixel font for headings**, **monospace** for UI/code,
  **sans-serif for long text**; all fonts self-hosted (no external font requests).
- **One main mascot** (Stuffy, a pink pixel axolotl) plus **one sticker per tool**,
  and a small cast of extra animals for easter eggs; original pixel art under
  GPL-3.0-or-later, idle animations of two poses (ADR 0008). The mascot never speaks (no
  speech bubbles), and pages carry no filler copy.
- Palette: pink and violet for surfaces and accents; stickers keep their own bright
  colours so categories stay recognisable. Grid layout with thin cell lines.
  Tokens come from kern; the page list and component decisions of the exploration are in
  `docs/design/README.md` (reference).
- Seasonal decorations (winter, autumn, Christmas with Advent, Easter, Halloween, harvest
  festival and special days such as New Year, Valentine's Day, carnival, Women's Day, Earth
  Day, Europe Day, Pride, Unity Day, Nicholas Day and Human Rights Day; none in spring and
  summer) are a purely visual layer chosen by date; the admin can set *auto*, a fixed set
  or *off* (settings group `appearance`, field `season`: `auto` (the default), `off` or one of
  kern's set ids; public `GET`, `admin:settings:write` to change it), visitors can switch it off,
  and it never blocks content (details in the reference `docs/design/README.md`).
- QR codes offer two styles, *raw* and *stuffcloud* (violet modules, magenta
  finder squares, mascot in the centre); the stuffcloud style needs error-correction
  level H and an automatic scan test, falling back to raw.
- Destructive actions (delete site) need a typed confirmation; the 2FA code field is
  shown as `000-000` over one real input (kern's `CodeField`); it sends nothing by itself when the last
  digit is there.
- Accessibility: WCAG 2.2 AA contrast, full keyboard use, visible focus,
  `prefers-reduced-motion` disables all animation, decorative mascots are
  `aria-hidden`, touch targets >= 44 px. The checks (axe on every state in CI, keyboard map,
  focus and live-region rules) are in [`docs/ACCESSIBILITY.md`](ACCESSIBILITY.md).
- Performance: mascot animations are CSS `transform` keyframes with `steps()` on the
  delivered SVG art (no canvas loop, no script per frame), drawn at integer scales
  with `image-rendering: pixelated`, paused when off-screen or when the tab is hidden
  (measurements and alternatives: [ADR 0008](adr/0008-pixel-art-animation-runtime.md)).
- Responsive from phone to desktop.

## 13. Internationalisation and privacy

- German and English from the start; default from the browser language
  (`navigator.languages`), a manual switch that applies at once without a reload and is
  remembered in this browser (`localStorage`, no cookie); message catalogues in the repo with
  typed keys, `{name}` placeholders, CLDR plural forms and `Intl` number and date formatting;
  CI fails on a missing, unused or inconsistent key and on literal text in the app shell
  ([ADR 0011](adr/0011-spa-routing-and-i18n.md)); code and docs in English.
- App shell: header with the tool navigation, the link "Account" (the same for everybody: only the account
  pages ask the server who is signed in, [ADR 0028](adr/0028-session-in-the-browser.md); registration and password pages, [ADR 0030](adr/0030-link-secrets-and-password-pages.md)), search (Ctrl+K / Cmd+K) and the language switch,
  footer, skip link; path URLs with lazy-loaded routes and deep links per tool (the web server
  falls back to `index.html`); focus moves to the page heading and the title is announced on
  every navigation; 404, error and offline states (ADR 0011).
- No third-party trackers or analytics; no IP address in the database or the log (the throttles keep
  addresses in memory for a while); only technically necessary cookies (no consent banner, reasoning in
  [PRIVACY-AND-LEGAL.md](PRIVACY-AND-LEGAL.md)); data export and
  deletion by the person (`POST /api/v1/account/export`, with `?files=true` as a ZIP archive with the files of the sites, `DELETE /api/v1/account`, ADR 0045, ADR 0058).
- Pages about the server (A-12, [ADR 0044](adr/0044-privacy-and-legal-pages.md)): `/privacy` describes what the software
  stores, with the periods of this server; `/imprint` shows who runs it and where to report misuse. The operator writes their
  texts in the settings group `legal` (plain text, empty by default; `/admin/legal`). Both are in the footer of every page, in German
  and English, without an account and readable offline. They are a template and no legal advice; tests fail when a
  cookie, a browser storage key or a database table is added that the page was not written for.

## 14. Quality, CI and testing

Principle: tests are part of the security design, not an afterthought, and they
are run more than seems necessary from the first line of code. A check is never
weakened to make a PR green; a lowered threshold needs a reason in the PR.

Required checks (ruleset): `build`, `workflow-lint`, `gitleaks`, `claude-review`.
`build` is an aggregate job in `ci.yml` that is green only when every job of the
workflow succeeded, so jobs can be added without touching the ruleset. CodeQL runs
as one of those jobs (advanced setup, `codeql.yml`, not the default setup in the
repo settings).

On every PR and push (`ci.yml`):

| Job | What it enforces |
|---|---|
| `fmt` | `rustfmt` on the workspace and the fuzz targets |
| `clippy` | pedantic lint set from `Cargo.toml`, every warning an error: `unsafe` forbidden, no `unwrap`/`expect`/`panic`/indexing/unchecked arithmetic in non-test code |
| `test` | unit, property (proptest, 4096 cases, 48 to 256 for the ones that open a database), regression and doc tests, in debug and release (ten legs side by side: per profile the crates `db` and `app` in two parts each and all others); `--locked` everywhere |
| `docs` | rustdoc without warnings or broken links |
| `coverage` | `cargo-llvm-cov`, fails below 95 % of lines and of regions |
| `mutants` | `cargo-mutants` on the lines the PR changes (a push to `main` tests none; all mutants run nightly in `deep-tests.yml`), built with the profile `mutants`; a surviving mutant fails |
| `mutation-python` | `mutmut` over every `scripts/ci/*.py` (when a PR touches them, and on `main`), with line and branch coverage of the helpers first; `scripts/ci/mutation_gate.py` fails on a surviving mutant (ADR 0007, addendum) |
| `web-mutants` | StrykerJS over the scoped `.ts` files of `web/apps/web` (`src/tools`, `src/pdf`, `src/images`, `src/account`) and `web/packages/tools` that the PR changes, in four legs for `apps/web` (split by size) and one for `packages/tools`, without the results of an earlier run; any surviving mutant fails; never skips itself (ADR 0007, addendum) |
| `fuzz` | every cargo-fuzz target for 2 minutes with AddressSanitizer, starting from the committed seeds and the nightly corpus |
| `e2e` | Playwright in Chromium and Firefox against the built app: app shell, tool registry, worker pool in a real browser, and the privacy test (no request carries file content, no request leaves the own origin or is anything but a `GET` of an own asset, apart from the three narrow exemptions of the offline service worker, ADR 0017, the page's `fetch` of the season setting `/api/v1/settings/appearance`, ADR 0016 addendum, and of the tool switches `/api/v1/settings/tools`, ADR 0038, the reads of `/api/v1/settings/legal` and `/api/v1/features` by `/privacy` and `/imprint`, ADR 0044, and the calls of the account pages to the mocked API, ADR 0028); one leg for Chromium, two for Firefox (`--shard`), a test holds that every spec runs in both; no retries; axe joins with T-05 |
| `perf-budgets` | gzip size of the shell (first-load JavaScript, CSS, fonts) and of every tool (its lazy code, and what its workers can download) against the budgets in `perf-budgets.json` and the tool manifests; exact numbers in the job summary, fails with the files and the overshoot ([`docs/PERFORMANCE.md`](PERFORMANCE.md), T-25) |
| `lighthouse` | Lighthouse on the shell of the production build, median of 5 runs in a pinned Chromium: performance, accessibility and best practices at least 95; the minimum is never lowered (T-25) |
| `codeql` | CodeQL `security-extended` for Rust, Python and the workflows (JavaScript/TypeScript with `web/`); fails on any result, also weekly on `main` |
| `supply-chain` | `cargo-deny`: RustSec advisories (incl. unmaintained, unsound, yanked), licenses (section 3), crates.io only, no wildcard versions |
| `repo-checks` | CI helper tests, cookie scope gate (`check_cookies.py`: no `Domain` attribute, `Set-Cookie` only in the cookie module), crypto misuse gate (`check_crypto.py`), operator-domain gate (`check_operator_domains.py`) |

Nightly and on demand (`deep-tests.yml`, not required, failures handled like a red
PR): fuzzing for 45 minutes per target that grows and minimises the shared
corpus, the full mutation run (Rust and the Python CI helpers; StrykerJS over the whole `web/` scope), Miri over the whole test suite, property tests with
500 000 cases (528 to 2 816 for the ones that open a database), a fresh advisory check, and tests plus lints on the beta toolchain.

Test layers and what each must cover:
- **Unit tests** next to the code: every rule, every boundary on both sides
  (exactly at the limit and one past it), every error variant and its message.
- **Property tests** (`tests/properties.rs`): invariants for all inputs, for
  example "an accepted path joined onto the site root never leaves it" and
  "parsing is idempotent".
- **Regression corpus** (`tests/regression.rs`): known attack inputs (traversal,
  UNC and drive paths, NUL truncation, bidi spoofing, homographs, device names).
  Every bug and every fuzz finding becomes an entry here and a seed in
  `fuzz/seeds/`.
- **Fuzzing**: one target per parser of untrusted input (paths, subdomains, and
  archive entries (`zip_reader`), later multipart headers, Markdown, cookies, tokens, OpenAPI
  request bodies), each asserting invariants, not only "does not panic".
- **Mutation testing**: proves the tests check behaviour rather than just
  execute lines.
- **API integration tests** (from phase 2): every route against every role,
  including the negative cases (a user may not touch another user's site, an
  anonymous upload may not create a public site, an account outside a zone's
  "who may host" setting may not host there, a moderator may not change settings);
  authentication flows (password, passkey, TOTP, OIDC, recovery); rate limits; session
  and CSRF rules: every `Set-Cookie` of every route has the `__Host-` prefix and no
  `Domain=` attribute, every state-changing route refuses a missing or foreign `Origin`
  and a missing CSRF token, and cookies tossed for the parent domain are ignored.
- **Authorisation matrix test** (A-07): every declared route against every kind of caller
  (anonymous, each role with a session, a service account's session, tokens of each role with
  several scope sets) must answer what the hand-written matrix in the test says (401 for a client
  that is not logged in, 403 otherwise), including a token with admin scopes owned by a
  non-admin and a service account that tries to log in; every OpenAPI operation must have a
  declared policy (the application refuses to start otherwise), `docs/api/permissions.md` must
  equal the generated document, and property tests assert that a token never exceeds its owner.
- **Account tests** (A-03): an unknown login name or address, a service account and a wrong
  password get byte-identical answers after exactly one Argon2id check each (the enumeration
  test counts the checks instead of measuring time); `invite-only` refuses open registration and
  `oidc-only` every local one; invitations and reset tokens work once and expire; the throttles
  answer 429 with `Retry-After` without checking the password; the session cap ends the oldest
  session; the audit log holds no login name, address or token. Fuzz targets `account` (login
  names, addresses, the password policy) and `forwarded_for` (trusted proxies and
  `X-Forwarded-For`).
- **OIDC tests** (A-06): a software provider with keys made at run time gets everything wrong, one thing at a time (nonce, audience,
  issuer, times, `none`, HMAC with the public key, a foreign key, a changed part), and each is refused for its own reason. Fuzz
  target `oidc` (settings, discovery, key set, header, the claims behind a right signature, and what the browser brings back). The same over
  HTTP, end to end: replayed and late answers, two at once, another browser or session, slow, huge and broken answers, redirects, a new
  key, demotion by the groups, the last usable admin, a disabled account, taken and odd names, another issuer; the client
  secret is searched for in every answer, the audit log and the log.
- **Account administration tests** (A-09): random orders of role changes, disabling, logins, tokens, links
  and dry runs keep a usable admin and leave a disabled account no way in; two admins who remove each
  other at once, over two connections, leave one; a disabled account gets the byte-identical answer
  of a wrong password after the same single Argon2id check. Fuzz target `user_query` (the query of the
  list).
- **Audit log tests** (A-09): the pages of any combination of filters are, put together, the rows that a plain
  reading of the rules chooses; no filter reads more than its stretch of ids; the purge works in batches, keeps the
  newest row and gives no id out twice. Fuzz target `audit_query` (the query of the list).
- **Mail tests** (A-10): the `smtp` group is tested at every boundary (host names and addresses,
  ports, the login pair, `none` without credentials, the sender and its name, secret references
  and write-only values: a well-formed one is accepted, a malformed one refused, neither is echoed), with property tests and the regression
  corpus of header and protocol injections and the fuzz target `smtp_settings`; the message builder
  is fed the same hostile values and may not grow a header or a recipient; the SMTP transport runs
  against fake servers in plain text, with TLS from the first byte and with `STARTTLS` (which is
  required: a server without it gets nothing), including an untrusted certificate, a wrong name and a
  wrong password; the queue, the retries, the end of the schedule, the full queue and the logs (no
  address, name, token or server text) are tested with a recording transport; every login name or
  address, known or not, gets the same answer to a request for a reset link; the dev-stack smoke test
  registers an account, asks for a reset mail, reads it in Mailpit and redeems the link.
- **Cookie check** (since A-02): `scripts/ci/check_cookies.py` fails on any cookie with a
  `Domain=` attribute in any Rust file of the repository (sources, tests, `build.rs`, fuzz
  targets), Caddy file or script of `web/`, on `Set-Cookie` outside the cookie module, on cookie
  libraries and `document.cookie`, in addition to the per-route tests (which also cover the
  probe, metrics and fallback paths). It is defense in depth: the `SetCookie` type is the
  boundary.
- **Crypto check** (since #148): `scripts/ci/check_crypto.py` compensates the repository-wide
  CodeQL excludes of `rust/hard-coded-cryptographic-value` and `rust/weak-sensitive-data-hashing`:
  in product code (outside tests and `#[cfg(test)]`) a salted password hash, a key or salt from
  literal bytes and SHA-2 hashing may appear only at the reviewed call sites listed with their
  reason and exact count; MD5, MD4 and the legacy SHA-1 crates fail in code and in every
  manifest; `sha1` is allowed only for the HMAC-SHA1 of TOTP (ADR 0020) at the listed call site and
  manifests. As a dependency `cargo deny` bans `md5` and `sha1` too, except, unused, below `crypto-glue`
  (and its `x509-cert`), which only `webauthn-rs-core` brings (ADR 0034) (the `SHA1_FOR_LEGACY_USE_ONLY` constants of `ring` count as `sha1`).
- **Secret tests** ([#152](https://github.com/Mozra-the-great/stuffcloud/issues/152); exports and
  `plan` join with their issues): a distinctive canary value set through the API must be absent from every response, log line,
  metric, audit row, export, problem detail and `plan`/dry-run output, and from the database file
  and its write-ahead log except as ciphertext; a ciphertext moved to another field, or whose server was changed in the database, does not decrypt; rotation keeps every
  secret working, also one that is written meanwhile; a missing or wrong key leaves the app running
  with the affected features failing closed; the key file has the fuzz target `secrets_key_file`.
- **Operator-domain check** (SC-D, owner answer SF11): `scripts/ci/check_operator_domains.py`
  searches every tracked file and file name for the domains and e-mail addresses of the
  maintainer's list, which is never in the repository: the Actions secret (or variable)
  `STUFFCLOUD_FORBIDDEN_DOMAINS` (CONTRIBUTING.md describes how to set it). A listed domain is
  found case-insensitively, as itself and as any subdomain; an entry with `@` is one exact
  address (`local@domain`), found case-insensitively as a whole address (not inside a longer one,
  also with the `@` written `%40` or as an HTML entity) and never forbids its domain; the reserved
  names of RFC 2606 / 6761 are always allowed. The output names file, line and entry number,
  never the domain or address. Without the list (pull requests from forks and
  Dependabot receive no secrets) the step prints a notice and passes: a reduced check. Its
  tests use only reserved names, with a failing fixture per rule.
- **Listener tests** (hosting): on the tunnel listener the app address, internal sites
  and unknown names give the same response; forged `Host`, `X-Forwarded-*` and tunnel
  headers on the LAN listener never make a request count as coming from the internet. Plain HTTP
  on the tunnel listener is refused, an older TLS version too for every name, and a certificate of an authority the connector does not know
  ends the connection.
- **Edge tests**: the public routes in isolation, with hostile `Host`, cookie and
  header combinations; the response headers (CSP, `nosniff`, COOP, `noindex`)
  asserted for every kind of hosted content. `tests/serving/test_edge.py` runs the real `edge` behind the real Caddy, `test_site_passwords.py` the real `app` too; fuzz
  targets `site_address`, `password_form`, `read_once`, `site_pass`, `report_form` and `report_file`, and `forwarded_for` for the address of the client. Texts that can be read once (ADR 0074): of many visitors at one moment one gets it
  (`test_texts_once.py`, with the real `app`, `edge` and Caddy), and no failure or crash at any step of `app` shows one twice (`crates/app/src/text_reads_tests.rs`). Reports (ADR 0082): `test_reports.py`, from the visitor to the block and back.
- **Text tests** (hosted texts, ADR 0064): one corpus of attacks goes into every place where a text of a stranger gets into a page (code in
  every language, Markdown, raw files, names, titles). A strict reader, which knows the few elements that a page may have, reads every page of
  the tests and of the fuzz target `text_page`. A test and the fuzz target `text_repeat` repeat short pieces up to the largest size: time and memory have to grow with the length only. The same site is served by the real Caddy and opened in both browsers, on a site whose headers
  would let a script run: nothing runs, loads or is refused by a policy.
- **Archive tests**: crafted ZIP files (`crates/core/tests/crafted`; zip slip, symlinks, hard links,
  duplicate and case-colliding names, absolute names, zip bombs, nested
  archives, files that exceed quota in the middle of extraction).
- **Frontend** (from phase 1): typecheck, unit tests, Playwright e2e for every
  tool, axe accessibility checks (zero violations of the WCAG 2.2 A/AA and best-practice rule
  sets in both browsers, a keyboard-only walk of every tool, a reduced-motion test), and a test
  that no tool sends a request with file content. The e2e job runs against the production build plus test-only tools
  (`web/apps/web/e2e/`); every e2e test fails at its end when the page sent anything
  but a `GET` of an own asset (the account pages may call the mocked API, ADR 0028), and a test-only tool that leaks on purpose proves the
  check can fail. Visual checks are smoke screenshots attached to the report, never
  pixel comparisons.
- **Container**: the image runs as non-root with a read-only root filesystem;
  an image scan runs before publishing (phase 3).

Dependabot covers GitHub Actions and Cargo (workspace and fuzz); npm and Docker
are enabled with the frontend and the images. The Rust toolchain
(`rust-toolchain.toml`) and the pinned nightly in the workflows are bumped by
hand, together with `rust-version` in `Cargo.toml`.

Conventional commits, feature branches, PR review (existing repo rules).

## 15. Phases

1. **Tools + design**: app shell, design system, tool registry, all v1 tools,
   i18n, a11y baseline, CI test setup. No accounts, no hosting. The Rust
   workspace starts here with `crates/core` (path and subdomain rules) and the
   full test pipeline of section 14, so the pipeline exists before the code that
   needs it most.
2. **Accounts**: local auth, passkeys, TOTP, OIDC (authentik), roles, admin basics
   (`crates/db`, `crates/app`).
3. **Hosting**: zones and domains, text and code upload, expiry, passwords, burn,
   quotas, reports/takedown (`crates/edge`), CLI (`crates/cli`).
4. **Builder and templates**: multi-page GrapesJS, saved projects, four templates.

Hosting ships after auth and quotas on purpose: it is the security-critical part.

## 16. Decisions on the former open questions

1. **Mascot art:** original pixel art (Stuffy plus a cast of extra animals), licensed
   GPL-3.0-or-later like the repo. Extra animals and easter eggs are tracked in
   `docs/design/` (a frozen reference since ADR 0016; the art moves to kern, #199).
2. **Root domains per zone:** entered by the operator in the admin settings (Admin >
   Zones, issue H-02), any number of zones per instance, nothing hard-coded; the DNS
   provider is Cloudflare first. The first-run setup asks for the first zone.
   Changed 2026-11-16 (SF5, ADR 0009): visibility is per site, zones carry their own
   hosting policy, and the app may share a domain with zones (section 5).
3. **PDF compression:** light method first, Ghostscript only as optional extra
   (section 7). Decided in spike T-13 (ADR 0022): the light method alone; Ghostscript is
   measured and not shipped.
4. **Background removal:** U²-Netp by default, BiRefNet-lite opt-in (section 7). Decided in spike T-16
   (ADR 0024): U²-Netp on ONNX Runtime Web; BiRefNet-lite does not run in the single-thread WebAssembly
   runtime and stays a follow-up (#298).
5. **CLI distribution:** standalone binaries (Linux, Windows, macOS) attached to
   releases; no npm package (changed in draft 0.3, the CLI is Rust now).
6. **Retention:** audit log 12 months (`STUFFCLOUD_AUDIT_RETENTION_DAYS`, ADR 0035); handled reports 6 months after handling at the latest;
   unhandled reports until handled; no IP addresses in either.
7. **Public-site interstitial warning:** on by default, the admin can switch it off per
   zone (ADR 0009).
8. **Reference screenshots:** stay local and git-ignored (third-party material).
9. **Backend language (draft 0.3, 2026-11-14):** Rust (`axum`, `tokio`, SQLite)
   instead of Node.js/Fastify, because the instance is exposed and security and
   performance are the top priorities (rationale in section 4). The frontend stays
   Svelte/TypeScript with a client generated from OpenAPI. Considered and rejected:
   a Rust/WASM frontend (Leptos, Dioxus), because the tools depend on JavaScript
   and WASM libraries and the bundle-size budget; server-rendered pages for admin
   and hosting, because it would split the UI into two systems.
10. **Public surface (draft 0.3):** the server logic that public sites need
    (password, burn-after-reading, report) runs in the separate `edge` process,
    not in `app`, so the code reachable from the internet stays small and
    separately testable.
11. **Mascot animation runtime (2026-11-16):** CSS `transform` keyframes with `steps()` on
    the SVG art, paused off-screen and in hidden tabs, still pose under
    `prefers-reduced-motion`; canvas and background-position sprite sheets were measured
    and rejected ([ADR 0008](adr/0008-pixel-art-animation-runtime.md)).
12. **Zone model (2026-11-16, SF5):** any number of zones, each usable on the LAN and from
    the internet; visibility per site; per-zone hosting policy (who may host, anonymous,
    public sites, reserved names, sub-level, interstitial); anonymous sites always internal,
    signed-in users choosing internal or public per site where the zone allows public sites
    (SF10, 2026-11-19); the app on its own address,
    possibly on a domain shared with sites, protected by `__Host-` cookies without
    `Domain=`, an `Origin` check and CSRF tokens; internet origin decided by a separate
    tunnel listener, never by a header; a PSL entry optional
    ([ADR 0009](adr/0009-zone-model-and-shared-domain-isolation.md)).
13. **API-first and configuration as code (2026-11-16, #116, SF9):** no UI-only features;
    resources with natural keys, idempotent `PUT`, `ETag`/`If-Match`, dry-run; secrets as
    references or write-only values (SF12, encrypted in the database, key only from deployment
    configuration); scoped tokens incl. admin scopes and service accounts; full CLI parity with
    `validate`/`plan`/`apply -f`; bootstrap from environment and files; own Ansible collection
    and OpenTofu provider later, location decided when built (section 10,
    [ADR 0010](adr/0010-api-first-and-configuration-as-code.md)).

14. **Frontend components (2026-11-26, #121):** the base components come from the shared design
    kit kern with its `code` theme, consumed as a pinned release tarball and bumped by hand; app
    shell, pages, tools and fonts stay here ([ADR 0014](adr/0014-frontend-components-from-shared-design-kit.md)).
15. **kern is the design source (2026-11-26, #199):** the app takes its tokens from kern's `code`
    theme; `docs/design` and the design PDF are a frozen reference with no rebuild duty and no CI check;
    stickers, mascots, season sets and theme texts move to kern in a second step
    ([ADR 0016](adr/0016-kern-is-the-design-source.md)).

16. **Hosting rules (2026-12-23, SF41):** threat model, header sets, content types and the accepted
    risks are in [`docs/security/hosting.md`](security/hosting.md); account sites load from anywhere
    and send only to themselves, no service workers on sites
    ([ADR 0032](adr/0032-account-sites-load-anywhere-send-home.md)).

Architecture decision records for decisions 9, 10, 11, 12, 13, 14, 15 and 16 and for the choices in sections 4 to 8
and 14 are in [`docs/adr/`](adr/README.md).
