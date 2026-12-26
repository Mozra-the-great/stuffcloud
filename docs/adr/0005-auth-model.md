# ADR 0005: Auth model: local accounts, passkeys, TOTP and OIDC

- Status: Partly superseded by [ADR 0009](0009-zone-model-and-shared-domain-isolation.md)
  (the zone wording of decisions 1 and 6 and the second consequence: anonymous hosting is
  per site and per zone, session cookies are `__Host-` cookies with `Origin` and CSRF checks
  because sites may share the app's registrable domain) and by
  [ADR 0036](0036-refusals-name-the-token.md) (the actor of a refused API token in the audit log, addendum
  "authorisation"); the other decisions stay accepted.
  Sessions, CSRF and the data model: see "Addendum: sessions, CSRF and the auth data model"; local
  accounts, sign-up modes and password reset: see "Addendum: local accounts"
- Date: 2026-11-05 (SPEC draft 0.2; carried into draft 0.3 on 2026-11-14)
- Decided in: [SPEC 6](../SPEC.md#6-users-roles-and-authentication)

## Context

The app zone (LAN only) holds accounts, uploads, moderation and admin functions. The primary
deployment is a homelab with an identity provider (authentik) in front of other services, but
stuffcloud must also work without one, and must not lock the operator out if the provider is
down. Anonymous use of tools and of restricted hosting is a product requirement, so the
system has four roles from the start.

## Decision

1. **Roles:** anonymous, user, moderator, admin, with the capabilities in
   [SPEC 6](../SPEC.md#6-users-roles-and-authentication) (anonymous: all tools, internal
   zones, temporary hosting, no JavaScript in sites; user: public zones, permanent hosting,
   JavaScript, API tokens; moderator: reports and takedowns; admin: users, quotas, zones,
   settings).
2. **Local accounts** with e-mail and password (Argon2id), **passkeys (WebAuthn)**, **TOTP 2FA**
   and recovery codes.
3. **Generic OIDC with authentik as the primary and only tested provider.** In the homelab OIDC
   is the preferred login. Roles come from group claims through a configurable mapping (for
   example `stuffcloud-admins` to admin).
4. **Local accounts always remain available, and one local break-glass admin is required,**
   so the instance does not depend on the identity provider.
5. **Sign-up mode** is a setting: `open`, `invite-only` or `oidc-only`.
6. **Sessions** are HttpOnly, Secure, SameSite=Lax cookies scoped to the app zone only.
   **API tokens** for the CLI are hashed at rest, scoped and revocable.
7. **E-mail is optional infrastructure** (SMTP configurable). Without SMTP there are no
   reminders and no self-service reset; an admin resets instead.
8. **CPU-heavy hashing (Argon2id) runs on `spawn_blocking`,** never on the async workers
   (A-01, [#31](https://github.com/Mozra-the-great/stuffcloud/issues/31)).

## Consequences

- Positive: the homelab gets single sign-on and group-based roles, while a standalone
  instance still has full local authentication with phishing-resistant passkeys.
- Positive: session cookies scoped to the app zone cannot reach hosted sites, which live on
  other registrable domains (ADR 0002).
- Negative: three credential types plus OIDC are many flows to test: password, passkey, TOTP,
  OIDC and recovery, each against every role and with negative cases (SPEC 14, "API
  integration tests"; security review A-13, [#43](https://github.com/Mozra-the-great/stuffcloud/issues/43)).
- Negative: only authentik is tested; other OIDC providers are supported by the generic
  implementation but unverified.
- Negative: without SMTP, an admin must reset passwords by hand, and there are no expiry
  reminders.

## Open points

- The Rust WebAuthn library is chosen in A-04 ([#34](https://github.com/Mozra-the-great/stuffcloud/issues/34))
  after checking its licence against `deny.toml` and its native dependencies against the
  static, distroless build.
- The session store and the data model are in A-02 ([#32](https://github.com/Mozra-the-great/stuffcloud/issues/32);
  done, see the addendum below), the OIDC implementation and its end-to-end test against an authentik container in A-06
  ([#36](https://github.com/Mozra-the-great/stuffcloud/issues/36)). Wiring the authentik
  Application in the homelab is infrastructure and belongs in `homelab-infra` (open owner
  question SF3).

## Alternatives considered

The SPEC states the decision, not the rejected options; the following follow from its text.

- **OIDC as the only login:** not chosen as the default. It exists as the sign-up mode
  `oidc-only`, but local accounts and a break-glass admin always remain.
- **Local accounts only:** not chosen; in the homelab OIDC is the preferred login.
- **E-mail as required infrastructure:** rejected; SMTP is optional and the admin resets
  credentials without it.

## Links

- [SPEC 6](../SPEC.md#6-users-roles-and-authentication), [14](../SPEC.md#14-quality-ci-and-testing), [15](../SPEC.md#15-phases)
- Issues [#32](https://github.com/Mozra-the-great/stuffcloud/issues/32) (A-02), [#33](https://github.com/Mozra-the-great/stuffcloud/issues/33) (A-03), [#34](https://github.com/Mozra-the-great/stuffcloud/issues/34) (A-04), [#35](https://github.com/Mozra-the-great/stuffcloud/issues/35) (A-05), [#36](https://github.com/Mozra-the-great/stuffcloud/issues/36) (A-06), [#43](https://github.com/Mozra-the-great/stuffcloud/issues/43) (A-13)
- [ADR 0002](0002-static-hosting-and-origin-isolation.md)

## Addendum: sessions, CSRF and the auth data model (2026-11-19, A-02)

The open point "The session store and the data model are in A-02" is closed by A-02
([#32](https://github.com/Mozra-the-great/stuffcloud/issues/32)). It implements decision 6 as
amended by [ADR 0009](0009-zone-model-and-shared-domain-isolation.md) decision 8; nothing of
either record changes.

- **Data model** (`crates/db/migrations/0002_auth.sql`): `users` (login as the natural key,
  kind `person`/`service`, role `user`/`moderator`/`admin`; anonymous clients have no row),
  `credentials` (password, passkey, TOTP; filled by A-03 to A-05), `oidc_identities` (A-06),
  `recovery_codes` (hashes), `sessions`, and a `category` column (`resource`/`security`) on
  `audit_log`. No table stores an IP address.
- **Session tokens:** 32 random bytes from the operating system (`getrandom`), 64 lowercase hex
  digits in the cookie, stored only as SHA-256 (a plain hash suffices for 256-bit random
  values; a slow hash would only cost time on every request). A copy of the database holds no
  usable session.
- **Cookies:** `__Host-stuffcloud-session` (`SameSite=Lax`, `Max-Age` = remaining absolute
  lifetime) and `__Host-stuffcloud-csrf` (`SameSite=Strict`), both `Secure`, `HttpOnly`,
  `Path=/`, never `Domain`. The `core` type `HostCookie` cannot express a `Domain` attribute,
  the app reads only these two names byte for byte, and a name given twice counts as absent.
  CI enforces the rule twice: `scripts/ci/check_cookies.py` (job `repo-checks`, static scan,
  widened in the follow-up below) and an integration test that sends every route of the OpenAPI
  document and the fallback, probe and metrics paths and checks every `Set-Cookie`.
- **CSRF:** every request other than `GET`, `HEAD`, `OPTIONS` that is not an API-token request
  (a well-formed `Authorization: Bearer` header, see the follow-up below) must carry exactly one `Origin` equal to the app address (`STUFFCLOUD_APP_URL`),
  `Sec-Fetch-Site: same-origin` when the browser sends it, and an `X-CSRF-Token` header equal
  to the CSRF cookie (double submit, compared in constant time). With a session, the token must
  also be the one bound to it (its hash is stored in the session). The check runs for every
  path, also without a session, so the login form is covered. `GET /api/v1/auth/session` hands
  out the token. A request with a well-formed `Authorization: Bearer` header (API tokens, A-08) is
  never authenticated by cookie and skips these checks: a browser cannot add that header
  cross-site without a CORS preflight, which the app never allows.
- **Lifetimes:** idle timeout (`STUFFCLOUD_SESSION_IDLE_MINUTES`, default 480) and absolute
  timeout (`STUFFCLOUD_SESSION_ABSOLUTE_HOURS`, default 168), applied on every lookup; expired
  sessions are deleted when seen, on every login and at startup. Use is recorded at most once a
  minute.
- **Fixation and rotation:** a login always creates a new session and ends the one the request
  presented; `rotate_session` gives a session new tokens when its privilege changes (second
  factor, A-05); a role change ends every session of the account. Logout ends one session,
  "logout everywhere" all sessions of the account.
- **Audit:** security events (`user.created`, `user.role_changed`, `session.created`,
  `session.replaced`, `session.rotated`, `session.ended`, `session.ended_all`,
  `session.ended_by_role_change`, `session.expired`) carry internal ids only (`user:<id>` as
  the actor), never a login name, e-mail address, token, hash or IP address. Resource writes
  record the acting account and the credential (`user:<id>/session` or `user:<id>/token:<id>`,
  ADR 0023 addendum).
- **Interim authorisation:** until the permission matrix of A-07
  ([#37](https://github.com/Mozra-the-great/stuffcloud/issues/37)), reads stay open and writes
  need an admin session (`AdminWritePolicy`). A-07 replaced this, see "Addendum: authorisation".

Alternatives considered:

- **Signed (stateless) session cookies:** rejected; logout, "logout everywhere", role changes
  and timeouts need server-side state anyway, and a leaked signing key would forge every
  session.
- **A CSRF token in a readable (non-`HttpOnly`) cookie for the SPA to copy:** not needed; the
  token comes in the JSON of `GET /api/v1/auth/session`, so both cookies stay `HttpOnly`.
- **`Origin` check alone:** the issue and ADR 0009 require a token as well; the token also
  covers clients that strip `Origin` on some requests.
- **Trusting `SameSite`:** rejected by ADR 0009: hosted sites may be same-site with the app.


## Addendum: hardening after the security review of A-02 (2026-11-19, #134 to #137)

The review of [#133](https://github.com/Mozra-the-great/stuffcloud/pull/133) found no way to
read or forge a session, and four points that this addendum closes or accepts. Nothing in the
decisions above changes; the paragraphs "CSRF" and "Cookies" are made precise.

- **Only a well-formed bearer token skips the CSRF checks
  ([#134](https://github.com/Mozra-the-great/stuffcloud/issues/134)).** The first version
  skipped Origin, `Sec-Fetch-Site` and CSRF token for *any* `Authorization` header. Browsers
  attach cached HTTP credentials (`Basic`, `Digest`, `Negotiate`, `NTLM`) on their own, also to
  cross-site form posts, for example when a reverse proxy in front of the app asks for a
  login; such a request would have run anonymously without a CSRF check. The reasoning "a
  browser cannot add the header cross-site without a preflight" holds for one credential only,
  an explicit `Authorization: Bearer <token>`. `stuffcloud_core::authorization::classify` now
  sorts the header: **exactly one** field, the scheme `Bearer` (any case), one space and a
  `token68` credential of at most 512 bytes is an API client (cookies ignored, no CSRF check).
  Any **other scheme** is ignored: the request is handled as if it had no `Authorization`
  header (cookies work, writes need the CSRF proof), so a proxy that adds `Basic` neither breaks
  sessions nor opens a hole. (One more scheme has a meaning since
  [ADR 0069](0069-edit-links-of-texts.md): `EditLink`, which keeps the CSRF check.) A **malformed `Bearer`** header (no or bad credential) or **several
  fields** are refused with 401, never read as anonymous and never rescued by a cookie. Until
  the token store of A-08 ([#38](https://github.com/Mozra-the-great/stuffcloud/issues/38)) exists
  the credential syntax is the only check; A-08 narrows `is_credential` to the real token format
  and answers 401 for a well-formed token that names no token (never anonymous).
- **No CSRF rebinding by a cross-site `GET`
  ([#135](https://github.com/Mozra-the-great/stuffcloud/issues/135)).** `GET /api/v1/auth/session`
  used to bind a new CSRF token to the session whenever the browser sent the session cookie
  without a matching CSRF cookie. A cross-site top-level navigation does exactly that (the Lax
  session cookie is sent, the Strict CSRF cookie is not), so any page could invalidate the token
  of every open tab (a nuisance, no leak). Chosen fix: **`Sec-Fetch-Site`**. A new token is
  stored (database and cookie) only when the request is `same-origin` or `none` (typed address,
  bookmark) or carries no `Sec-Fetch-Site` at all (browsers before 2023 and non-browser clients,
  which no third party can steer); for anything else the endpoint answers the same JSON but
  stores nothing and sets no cookie. Rejected alternative: a deterministic token (HMAC of the
  session secret). It would need a server key with its own rotation and storage, and the stored
  hash of the session would become redundant; the header check needs no new secret and no
  state, and the residual case (a browser without fetch metadata) is the situation before the
  fix, restricted to old browsers. The typed client retries a write **once** with a fresh token
  when the server refuses it for its CSRF token (`refreshCsrfToken` option; origin and fetch
  metadata refusals are never retried).
- **Session lookups no longer take the write lock for nothing
  ([#135](https://github.com/Mozra-the-great/stuffcloud/issues/135)).** `find_session` reads in a
  deferred (read-only) transaction first; an unknown token and a valid session whose last use
  is less than a minute old are answered without a write. Only a touch or the deletion of an
  expired session opens a write transaction, which looks the row up again (the session may have
  ended in between). A client that sends random session cookies therefore cannot queue writers
  behind each other or behind `edge`.
- **Refusals are counted, their log line is rate limited
  ([#135](https://github.com/Mozra-the-great/stuffcloud/issues/135)).** Every refusal increments
  `stuffcloud_auth_rejections_total{reason}` (`reason` is a rule name such as
  `missing_origin`, `token_mismatch` or `invalid_authorization`, never a request value) and
  logs one `warn` line per 10 seconds with the number of lines suppressed in between.
- **A `Set-Cookie` can only be built by `HostCookie`
  ([#136](https://github.com/Mozra-the-great/stuffcloud/issues/136)).** `HostCookie::set` and
  `clear` return a `SetCookie`, a newtype with a private field that is the only type the helper
  `append_cookie` accepts, so no module can attach an arbitrary cookie string. The static gate
  `scripts/ci/check_cookies.py` is defense in depth and now also scans tests, `build.rs`,
  benches, fuzz targets and future crates (every `*.rs` of the repository), reads escaped,
  `concat!`-ed and raw names, sees multi-line `.domain(` calls, `CookieJar`/`Cookie::new`-style
  library APIs and cookie libraries in `Cargo.toml`, scans `Caddyfile*`/`*.caddy` for
  `Set-Cookie` and `Domain=`, and `web/` for `document.cookie`, `cookieStore` and cookie
  libraries (allowlist `WEB_COOKIE_ALLOWLIST`, empty). Every bypass has a failing fixture in
  `scripts/ci/test_check_cookies.py`. What it cannot see (a header name or attribute assembled
  at run time from non-literal pieces) is the reason the type, not the scan, is the boundary.
  The runtime test now also sends the probe, metrics, fallback and bare-prefix paths.
- **Origin ports are canonical ([#137](https://github.com/Mozra-the-great/stuffcloud/issues/137)).**
  `Origin::parse` refuses a port with a leading zero (`:0443`): browsers never send one, and
  accepting it would have made a non-canonical text equal to the app origin.

### Accepted residual risks

- **Cookie tossing can log a user out.** A cookie name that appears twice counts as absent and
  the app clears the session cookie in its answer. A sibling host under the same registrable
  domain (a hosted site with scripts) can plant a second `__Host-stuffcloud-session` for the
  parent domain in browsers that do not enforce the `__Host-` rules for such a cookie, or with
  the nameless-cookie trick, and so end the user's session on their next request. It reads
  nothing and gives no access; it is the denial of service already accepted in SPEC 5.5, and
  the mitigations there apply (restrict the zone to trusted accounts, use a sub-level or
  another zone, or request a PSL entry). Not sending a clear for an ambiguous cookie would
  not help: the session would still not be found, and the stale cookie would stay.
- **Timeouts depend on the wall clock.** Idle and absolute timeouts compare the stored Unix
  times with the system clock (`SystemClock`). A clock that jumps forward ends sessions early,
  one that jumps back extends them until it catches up; an operator who needs the timeouts to
  hold keeps the host in sync (NTP or chrony). The database stores no monotonic time because it
  must survive restarts and be shared with `edge`.
- **Browsers without `Sec-Fetch-Site`** still let a cross-site navigation rebind the CSRF token
  of a session whose CSRF cookie is missing, as before the fix (see above); the effect is a
  failed write that the client repeats with a fresh token.

## Addendum: authorisation (2026-11-19, A-07)

A-07 ([#37](https://github.com/Mozra-the-great/stuffcloud/issues/37)) gives the roles of
decision 1 and the token scopes of
[ADR 0010](0010-api-first-and-configuration-as-code.md) decision 5 their meaning and replaces
the interim `AdminWritePolicy`. No decision above changes.

- **One pure decision function in `core`** (`stuffcloud_core::policy::decide`): (subject,
  requirement) to allow or deny, deny by default. The subject is anonymous, an account with a
  session, or an API token with its owner; a route's requirement is `public`, `session` or a
  permission. `app` only wires it to the router (`app::access`).
- **The matrix is data**: `policy::grant` names for each permission the lowest role that has
  it and whether anonymous clients do. It is a `match` without a wildcard, so a new area does
  not compile until its row is written. The roles are ordered; a higher role has everything a
  lower one has. `docs/api/permissions.md` is generated from the matrix and the route table
  (`stuffcloud-app permissions`), and a test fails when it is stale.
- **Permissions and scopes are one vocabulary**: `<area>:<read|write>`, areas as in SPEC 10.4.
  `write` includes `read` of the same area. Scopes are parsed exactly (no trimming, no case
  folding, no wildcards), with a fuzz target asserting the round trip.
- **Token = scopes intersected with the owner's role**, evaluated at every request with the
  owner's role as stored now. So a token never exceeds its owner, and an admin scope stops
  working when the owner loses the admin role without touching the token. A token may create
  tokens only within its own scopes (`scope::beyond`, the one subset rule, used by A-08).
- **Service accounts** have no session: a session of a service account is refused by the policy
  even if one existed (defence in depth), and `start_session` answers 403, counts the refusal
  and audits it (`login.refused`, internal id only).
- **Moderators** hold `moderation` and `admin:blocklist`, as SPEC 6 and 8.6 give them reports,
  takedowns and blocklist entries; every other `admin:*` area is admin only. Anonymous clients
  hold only `sites:write` (creating temporary internal sites where a zone allows it).
- **Zone rules** are a second pure function, `hosting::may_host`, over a `ZonePolicy` (ADR 0009
  decision 3): enabled flag, hosting roles or an allow-list of accounts that replaces them,
  anonymous hosting, public sites. Anonymous sites are internal, temporary and without
  JavaScript. The zone resource itself (H-02) only has to build the `ZonePolicy`.
- **Every route declares its requirement.** Routes are registered through `app::access::Endpoints`
  with the requirement next to the handler; a guard in front of the handler runs after
  authentication and refuses with 401 (not logged in) or 403. `access::verify` (called at startup) compares the
  table with the OpenAPI document at startup and fails the start for an operation without a
  declared policy; tests enumerate every operation against every kind of caller and check that
  `server.rs` registers no route another way. Handlers no longer authorise themselves: the
  resource helpers (`resource::get/put/delete`) assume the guard has run.
- **Audit of refusals**: an authenticated account that is refused gets an `access.denied` row
  (actor `user:<id>`, kind the permission area, key `<level>:<rule>`), at most once a minute per
  account, permission and rule (in-memory limiter, bounded), so a client that hammers a
  forbidden route cannot turn requests into database writes. Anonymous refusals are not audited
  (they could fill the log at will) but counted in `stuffcloud_auth_rejections_total{reason}`.
- **Session routes**: logout and "logout everywhere" require a browser session of a person
  (`session`); a token cannot end a session.
- **Reads of settings groups** the client needs before it logs in stay `public` (ADR 0010
  decision 4: the API is LAN-only and these hold no secret); a group that may hold anything
  private declares `admin:settings:read` for its `GET`.
- **Not yet decided here, left to the routes that need it**: object-level rules (an account may
  touch only its own sites and tokens, a moderator any site) are checked by the handlers of
  those routes next to the area permission; `Account` carries the login name so zone
  allow-lists can be applied without a second lookup.

Alternatives considered:

- **Authorising inside each handler** (what the interim policy did): rejected; a forgotten call
  is a hole, and nothing could enumerate the routes. The guard cannot be forgotten because the
  route cannot be registered without one.
- **A role column per route in the OpenAPI document**: the document describes the shape of the
  API; the table that enforces it is the code, and the document is checked against it.
- **Copying the scopes and the role into the token**: rejected; a role change would then need a
  token sweep, and a demoted admin's token would keep working until it expired.


## Addendum: local accounts (2026-11-19, A-03)

A-03 ([#33](https://github.com/Mozra-the-great/stuffcloud/issues/33)) implements decisions 2
(passwords; passkeys and TOTP follow in A-04/A-05), 4 (the break-glass admin), 5 (sign-up modes)
and 7 (reset without SMTP), and the session cap, login throttling and periodic purge asked for in
the security review of A-02. No decision above changes.

- **Argon2id** (`argon2` crate, RustCrypto, MIT OR Apache-2.0), version 19, 16-byte random salt,
  stored as a PHC string in `credentials` (at most one password per account). Defaults are
  OWASP's first recommendation (19 MiB, 2 iterations, 1 lane), configurable through
  `STUFFCLOUD_ARGON2_MEMORY_KIB` / `_ITERATIONS` / `_PARALLELISM` (memory 7 MiB to 1 GiB). The
  start-up log line "password hashing ready" reports how long one hash took (`hash_ms`); the
  operator raises the memory until it nears a few hundred milliseconds or lowers it on a small
  host, keeping one of OWASP's equivalent pairs (46 MiB x 1, 19 MiB x 2, 12 MiB x 3, 9 MiB x 4,
  7 MiB x 5). A hash made with other parameters is replaced at the next successful login.
  Hashing runs on the blocking pool (decision 8) behind a semaphore of as many slots as the host
  has cores (at most 16), so a login flood queues (and meets the request time limit) instead of
  exhausting memory. Passwords are hashed and compared in NFKC (NIST SP 800-63B).
- **No enumeration by answer or timing.** An unknown login name or address, a service account,
  an account without a password and a wrong password all get the same 401 `invalid-credentials`
  document after exactly one Argon2id check: accounts without a stored hash are checked against
  a dummy hash made at start-up with the current parameters. The failed-login audit row of an
  existing account is written in the background, so the answer does not wait for a write that an
  unknown account would not cause. The test counts the Argon2 checks per path instead of timing
  them (timing tests are flaky; the count is what makes the time equal). Residual: a hash made
  with older parameters takes a different time until the account's next login rehashes it.
  Registration tells whether a login name or address is taken (unavoidable without verifying the
  address by e-mail, A-10); in `invite-only` the invitation is checked first, so only holders of
  a valid invitation can ask, and registrations are throttled per client address.
- **Password policy**, length based: at least 12 characters (`STUFFCLOUD_PASSWORD_MIN_LENGTH`, 8
  to 128), at most 256 (1024 bytes, also the bound of every password field before hashing), not
  the login name, the address or its local part, not one repeated character. The breached-password
  check is an **offline** list the operator may supply (`STUFFCLOUD_PASSWORD_BLOCKLIST_FILE`, one
  password per line, kept in memory as 64-bit SHA-256 prefixes); stuffcloud never contacts a
  breach service (no k-anonymity request either: the API is LAN-only and must work without
  internet).
- **Throttling instead of lockout** (in memory, never stored or logged; `app::throttle`). Per
  client address (the TCP peer; behind the proxies listed in `STUFFCLOUD_TRUSTED_PROXIES` the
  right-most untrusted `X-Forwarded-For` entry; IPv6 by /64): 20 free failures (failed logins,
  wrong current passwords, unknown reset tokens), then waits of 1 s doubling to 15 minutes. Per
  typed login name or address (hashed, so the table holds no names): 10 free failures, then the
  same waits; it counts unknown names exactly like known ones. Registrations: 5 per address, then
  waits from one minute to an hour. A throttled attempt is answered 429 with `Retry-After`
  without being checked. **Trade-off of the per-account rule:** an attacker with a few addresses
  can keep an account waiting. It is bounded: the wait never exceeds 15 minutes and every attempt
  after it is checked again (no lockout an attacker could extend indefinitely), and an address
  that logged in to the account within the last 30 days skips the per-account rule (it keeps its
  own address rule), so the owner's usual devices are not affected. A client behind the same NAT
  as an attacker shares the address rule; that is the price of throttling by address at all.
  The tables are bounded (50 000 keys each; forgotten keys first, then the oldest) and forgotten
  on restart.
- **Sessions:** login and registration start the session through `auth::start_session` (the
  presented session ends: no fixation; the answer carries the new CSRF token). At most
  `STUFFCLOUD_SESSION_MAX_PER_USER` sessions per account (default 10): the oldest beyond it end
  (`session.evicted`). Expired sessions, invitations and reset tokens are purged every 10 minutes
  besides the purges on login, lookup and start.
- **Sign-up modes** (settings group `signup`, default `invite-only`): `open`, `invite-only`
  (single-use invitations created by an admin, 1 to 720 hours, optionally bound to one address,
  at most 1000 pending), `oidc-only` (no local registration; admins still have the break-glass
  account). Anonymous writes (login, register, reset) pass the `Origin` and CSRF checks like any
  write (#134).
- **Password reset without SMTP:** an admin asks for a link
  (`POST /api/v1/admin/users/{login}/password-reset`), or the operator runs
  `stuffcloud-app reset-link <login>` on the host (the break-glass path when no admin can log
  in). The token is 32 random bytes, stored as SHA-256, valid for 60 minutes, single use, one per
  account (a new one replaces the old); the link carries it after `#`, so it never reaches a
  server log or a `Referer`. Redeeming it sets the password and ends every session of the
  account. A-10 adds the self-service request over e-mail on the same table.
- **Bootstrap admin:** `STUFFCLOUD_BOOTSTRAP_ADMIN_LOGIN`, `_EMAIL` (optional) and `_PASSWORD`
  or `_PASSWORD_FILE` create the first admin in the bootstrap transaction on the first start; a
  weak or listed password stops the start. Later starts ignore the variables with a log line.
- **Audit:** `user.created`, `password.changed`, `password.reset_issued`, `password.reset`,
  `invitation.created`, `invitation.used`, `invitation.revoked`, `login.failed` (existing
  accounts only, at most once a minute per account), `session.evicted`,
  `session.ended_by_password_change`, `session.ended_by_password_reset`: internal ids only.

Alternatives considered:

- **Account lockout after N failures:** rejected; anyone could lock out any account by typing
  wrong passwords. The backoff with the known-address exemption limits guessing without that.
- **bcrypt or scrypt:** Argon2id is OWASP's first choice and memory hard; bcrypt truncates at 72
  bytes.
- **An online breach check (k-anonymity range queries):** rejected for now; the app runs in the
  LAN and must not depend on an outside service. The offline list gives the same check.
- **A timing test with a stopwatch:** rejected as flaky; counting the Argon2 checks proves the
  equal work deterministically.

## Addendum: hardening after the security review of A-03 (2026-11-19, #145 to #147)

The security review of the local accounts (PR #142) found a race in the throttles, a shared
throttle behind an unlisted proxy and a handful of smaller gaps. No decision above changes; the
throttling paragraph of the A-03 addendum is made precise as follows.

- **Attempts are reserved, not just checked
  ([#145](https://github.com/Mozra-the-great/stuffcloud/issues/145)).** The throttle used to
  read the wait before the Argon2 check and count the failure after it, so thousands of parallel
  requests (HTTP/2 multiplexing) all passed the check. Now `Throttles::reserve_login` takes the
  attempt's place in the address and account counts under the same lock that reads them; an
  attempt still being checked counts like a failure (`Rule::wait_in_flight`): while free failures
  remain each running attempt takes one, beyond them at most one attempt per key runs at a time.
  A key therefore gets exactly `free + 1` checks however the requests interleave (property test,
  and integration tests that send 60 logins or 40 password changes at once against a frozen
  clock and count the Argon2 checks: 11 per account, 21 per address). The reservation is
  settled when the answer is known: a failure is booked, a success refunds the place, a request
  that was never checked is refunded, and a reservation dropped unsettled (error, cancelled
  request) counts as a failure. The same applies to password changes and reset tokens (address
  only); registrations count at the check, under one lock.
- **The hashing queue is bounded.** At most `QUEUE_PER_SLOT` (8) requests per hashing slot wait,
  each for at most 5 seconds; beyond that the answer is 429 `too-many-requests` with
  `Retry-After: 1` and the detail "the server is busy checking other passwords" at once. Such a
  request was not checked and is not counted as a failure. A flood therefore costs legitimate
  logins a quick retry instead of a time-out.
- **One account, one count.** The account rule counted the typed text, so a login name and an
  e-mail address had 10 free failures each. After the lookup the attempt now also counts on the
  account's internal id. When that count refuses, the password is checked against the dummy
  hash only and the answer is the usual 401 `invalid-credentials`: a 429 would tell that the two
  names belong to one account. Unknown names keep their typed-text count only, as before.
- **Unlisted reverse proxies
  ([#146](https://github.com/Mozra-the-great/stuffcloud/issues/146)).** Without
  `STUFFCLOUD_TRUSTED_PROXIES` every client behind Caddy has Caddy's address: 20 failures by
  anyone throttle everybody, and one login made the proxy address "known" for the account.
  When the list is empty and the peer is on a local network (`client_ip::is_internal`: loopback,
  RFC 1918, RFC 6598, link-local, IPv6 ULA and link-local), the app now treats the peer as an
  unlisted proxy: no address is exempt from the account rule and no login makes one known, and a
  request that carries `X-Forwarded-For` or `Forwarded` logs a warning at most once an hour
  (naming no address). The rule does not depend on the headers, because a proxy may send none;
  a direct connection from a LAN address without a proxy is not a supported deployment (the app
  listens on loopback, its container is reachable only through Caddy), so it costs nothing
  there. `compose.dev.yml` gives the stack network a fixed subnet and lists it; the smoke test
  of the dev stack proves that a client inside the Caddy container is still checked while the
  host waits. The README tells every deployment behind a proxy to set the variable.
- **Throttle tables cannot be flushed
  ([#147](https://github.com/Mozra-the-great/stuffcloud/issues/147)).** A full table (50 000
  keys) used to drop the key with the oldest failure, so a flood of fresh keys could push out
  the counter of an account under attack. It now drops a sixteenth of the table at once (the scan
  runs once per 3 125 new keys instead of on every one): keys whose window has passed first,
  then the fewest failures, then the oldest, never a key with a running attempt. A flood with
  one failure per key therefore never reaches a counter that is actually throttling; to push it
  out an attacker would need 50 000 keys with more failures each. The periodic purge (every
  10 minutes) sweeps forgotten keys, so the drop under the lock is rare. Known addresses are
  capped at 16 per account (the account's own oldest one makes way), and when the table is full a
  new address stays unknown instead of removing someone else's: an attacker with an account of
  their own cannot log in often enough to strip another account's exemption.
- **A password change voids an open reset link.** `set_password` deletes the account's
  `password_resets` row in its transaction, so a link issued before the change (and perhaps
  leaked) cannot undo it. Redeeming a link already deleted it.
- **Argon2 floor.** The memory may no longer go below OWASP's minimum for the configured
  iterations (47104 KiB x 1, 19456 x 2, 12288 x 3, 9216 x 4, 7168 KiB with 5 or more); a weaker
  pair stops the start with the list of pairs. The defaults sit exactly on the second pair.
- **Admin reset links come from the host only.** Through the API a stolen admin session or
  admin token could issue a reset link for any other admin and take the account over for good.
  `POST /api/v1/admin/users/{login}/password-reset` now answers 403 for an admin account
  (including the caller's own; a password change is the way to change it); the operator's
  `stuffcloud-app reset-link <login>` on the host still issues one. A re-authentication step was
  considered and rejected: an API token has no password to repeat, and the host command is the
  break-glass path anyway.
  *Superseded in part by ADR 0025 (#299): the reset link is now a step-up route and an API token
  never issues one. An admin account still gets no reset link through the API.*
- **Bootstrap secrets.** The docs recommend `STUFFCLOUD_BOOTSTRAP_ADMIN_PASSWORD_FILE`, and the
  log line of every later start asks to remove the variables and the file from the deployment.

### Accepted residual risks

- **The known-address exemption is per address, not per device.** Anyone sharing the owner's
  address (the same NAT, CGNAT pool or IPv6 /64) inherits the owner's exemption from the account
  rule. They still have the address rule, which is shared with the owner and throttles both of
  them after 20 failures per hour, so the guesses stay bounded. Binding the exemption to a
  long-lived signed "known device" cookie would close this, but adds a third cookie with its own
  lifetime, revocation and privacy questions; it is left for the passkey work (A-04), where
  devices become first-class.
- **Throttles are per process and forgotten on restart**, as before: an attacker who can restart
  the app has other options.

## Addendum: which answers clear the session cookie (2026-12-19, #308)

No decision above changes; the clearing rule of the A-02 addendum is made precise.

- **An answer that sets the session cookie is never followed by a clear.** A browser applies
  `Set-Cookie` headers in order, and the middleware added its clear after the handler ran, so a
  login, a registration or the second login step with an expired, unknown or malformed cookie
  answered `authenticated: true` and deleted the new session at once. The middleware now looks
  at the answer first and adds no clear when it sets (or clears) the session cookie itself.
- **A well-formed token that names no session is not cleared.** A browser deletes a cookie by
  name, not by value. After a rotation (step-up, confirming or switching off the authenticator
  app) or a new login, a request still in flight with the old token finds no session, and its
  clear deleted the new cookie that the browser had stored in the meantime. Such a token
  authenticates nothing (tokens are 256-bit random and never reused); the browser keeps it
  until its `Max-Age` (the absolute timeout) or the next login, or a logout of a live session,
  replaces it (`DELETE /api/v1/auth/session` with a token that names no session answers 401
  without a cookie).
- **Still cleared when nothing replaces it:** a malformed or ambiguous cookie (the residual risk
  of cookie tossing above is unchanged) and a cookie whose session has just expired. An expired
  session is reported once, by the lookup that deletes it, and never by a rotation or a login
  that replaces a live session, which leave the old token unknown. Only a lookup before the
  periodic purge (every 10 minutes) finds it expired; once the purge has deleted the row the
  token names no session (`Unknown`), is not cleared and stays until its `Max-Age`, which is
  harmless for the same reason (it authenticates nothing). The only way that clear can
  meet a newer cookie is a login from the same browser that completes while the one request
  that saw the expiry (an anonymous request by then) is still running; the effect is the old
  symptom (log in again), not a security loss, and is accepted.

## Addendum: login and accounts after the ultrareview (2026-12-19, #307)

An independent multi-agent review of the login, session, account and password code found four
gaps and four nits. No decision above changes; the A-03 addenda are made precise as follows.

- **A login that overlaps a reset or a change starts nothing.** The login reads the stored hash,
  runs the slow Argon2 check outside any transaction, and then writes. A reset or change that
  committed during the check ended every session, and the login then started a new one for the
  old password; with outdated Argon2 parameters it even wrote a new hash of the old password
  over the new one. Now the login's write is one immediate transaction
  (`Database::complete_password_login`) that first compares the stored PHC string with the one
  the password was checked against and only then records the use, stores the new hash, and
  opens the challenge (second factor) or starts the session. A different string means the
  password changed: nothing is written and the answer is the 401 `invalid-credentials` of a
  wrong password, booked as a failure. The second login step reads the stored hash before it
  checks the code and starts the session only while it is unchanged
  (`Database::create_session_for_password`); a change before the check has ended the challenge
  already. *Why the PHC string and not a version counter:* every hash has its own random salt,
  so an equal string is the same write; a counter would need a migration and a second source of
  truth. The cost is that two logins overlapping right after a parameter change race for the
  rehash, and the slower one gets a 401 and logs in again.
- **The Argon2 bound holds against cancelled requests.** The hashing slot was held by the
  request's future, so a client that hung up (or an HTTP/2 stream reset, or the time limit)
  returned the slot while its hash kept running on the blocking pool: up to 512 runs instead of
  16. The slot is now an owned permit that moves into the blocking job and is returned when the
  hash ends.
- **A reset link records its origin** (migration 0010, `password_resets.origin`: `operator` for
  the command line on the host, `admin` for an admin through the API, `self` for the owner's
  request by e-mail). `created_by` could not tell the operator's link from the owner's (both
  NULL; it also turns NULL when the issuing admin is deleted). Two rules use it:
  - *Only the operator's link reaches an admin account* (decision of #147, now also at
    redemption). A promotion to admin deletes the account's link unless it is the operator's
    (`set_role`), and redeeming a link whose account is an admin by now, however it became one,
    is refused unless the operator issued it (the same 422 as an unknown link). Both lines are
    kept: the deletion closes the gap, the check at redemption holds if a role ever changes
    another way. *Chosen over deleting every link at a promotion:* the operator's link is the
    break-glass path, and it is the one origin that may reach an admin anyway.
  - *A request never voids an issued link.* The self-service request already left a valid
    admin's link alone; it replaced the operator's after the cool-down, so anybody who named the
    login could void the link the operator had just handed over. Now only a link of origin `self`
    is replaced by a request; a valid `operator` or `admin` link answers like the cool-down.
  Links open at the upgrade become `admin` when they name an admin and `self` otherwise (the two
  NULL origins cannot be told apart, and `self` is the narrower: it reaches no admin account and
  a request replaces it, as before). A link lives at most an hour.
- **Unlisted proxies behind a list (refines #146).** The guard fired only with an empty
  `STUFFCLOUD_TRUSTED_PROXIES`. With a list that misses the proxy's current address (a new
  container address, an IPv6 path, a second proxy) every client again shared one bucket, the
  exemption was on and nothing was logged. A local peer that is not on a non-empty list and sends
  `X-Forwarded-For` or `Forwarded` is now an unlisted proxy too: no exemption, and the warning
  (once an hour, no address), whose text now says the list "does not list" the peer. Without
  forwarding headers such a peer stays a local client taken at its word, because next to a list
  a LAN client without a proxy is plausible.
- **A login purges only its own account's expired sessions.** `create_session` ran the purge of
  every expired session inside its write transaction, on columns without an index: a scan of
  every session under the write lock on every login. It now purges the account's expired
  sessions through the account's index (so the session cap counts no dead ones); the other
  accounts' are left to the periodic purge (every 10 minutes) and to lookups. *Chosen over two
  new indexes:* the purge orders by id and ORs two ranges, so without statistics SQLite may well
  keep scanning; the per-account query is bounded by the session cap.
- **The password change and the step-up read the password by id.** They looked the account up
  by its stored login name after parsing it again, so a name stored under older rules made both
  answer 500, and the change read the account twice. Both now read the stored hash by the
  account's id (`Database::password_hash`).
- `crates/db/src/accounts.rs` uses `stuffcloud_core::session::HOUR_MS` instead of its own copy.

The tests: `crates/db/src/accounts_login_tests.rs` (the race in both orders, the origin, the
promotion, redemption for admins, a property test over changes and logins),
`crates/db/src/auth_tests.rs` (the per-account purge), the race through the handler with a held
hashing slot in `crates/app/src/accounts.rs`, the cancelled request in `crates/app/src/password.rs`,
`crates/app/tests/integration/accounts.rs` and `mail.rs`, the migration test in
`crates/db/src/migrate.rs`, and for the proxy rule a unit, property and regression test, the fuzz
target `forwarded_for` and two seeds.

*Superseded in part by [ADR 0027](0027-throttle-count-of-a-session.md) (#305): a password change
counts with the attempts from the account's sessions, without the known-address exemption. The second login
step needs no comparison of the password any more (`create_session_for_password` is gone): its code
check and its session are one transaction ([ADR 0020](0020-second-factor-and-step-up.md) addendum).*

*The unlisted proxies are recognised by wider rules since #327, see the next addendum.*

## Addendum: a credential has to hold when its write runs (2026-12-22, #327)

The verification of #307 found two races of the same kind as the login's, a gap in the proxy rule
and smaller points. No decision above changes; the A-02, A-03 and #307 addenda are made precise.

- **Every write of a caller checks its session or token inside the write transaction.** A request is
  authenticated once, before its body is read. A client that held the last byte back until just
  before the time limit therefore wrote after the session had been ended by a logout, a reset or
  "log out everywhere"; only the token writes looked again (#317). Now a handler writes through
  `AppState::db_as`, whose database handle (`Database::acting_as`) looks the credential up at the
  start of every write transaction. If it is gone, the answer is 401 and nothing is written, for an
  idempotent `PUT` and a dry run too. A session is found by its id **and** the hash of the token the
  request presented, and must be younger than the absolute timeout, so a request made with a token
  from before a rotation does nothing either. *Chosen over a check per operation:* all write
  transactions of a caller are opened by one function, a test counts them, and another sends every
  declared route that writes with a credential that has just ended; a new route has to be added there.
  It covers invitations made by a token as well (the first point of #323). *Not checked again:* the
  age of the step-up, the scopes of a token and the owner's role are those of the authentication
  (a change of role ends the sessions of the account, and a token's own writes compare both, #320).
  `GET /auth/session` binds a CSRF token to the session; when that has ended it answers as for a
  client without one.
- **A password change replaces only the password it was checked against.** It read the hash, ran two
  Argon2 hashes and wrote unconditionally, so it could overwrite the password a reset or another
  change had just set. The write now compares the stored hash first (`Database::change_password`);
  when it differs the answer is 401 and nothing is written. After a reset the session is gone, so the
  comparison matters for two changes from one session.
- **A step-up counts only for the password it was checked against**, compared in its transaction
  before the code is looked at: a code is not used up, and the answer and the count are those of a
  wrong password.
- **What a password change costs.** An error of the server while it reads or writes is refunded, like
  in the second factor (#305). A request cancelled before the current password was compared counts as
  a failure, so hanging up makes no guess free; one cancelled later does not, because the password
  was right.
- **Unlisted proxies (refines #146 and #307).** Three set-ups still put every client into one throttle
  bucket with the exemption on and no warning. With a non-empty list a request now counts as one
  through an unlisted proxy when
  - the peer is not on the list and forwards, *whatever its address* (it had to be a local one);
  - the peer is on the list but no client comes out of `X-Forwarded-For`: the header is missing or
    broken, or names only listed proxies;
  - the header names further hops beyond the address that came out as the client: that "client"
    forwarded for them, so it is a proxy itself.

  Accepted: a client can write hops of its own into the header when the listed proxy appends to it
  instead of replacing it. It then loses its own exemption and may cause the hourly warning, nothing
  more. A client whose own address is inside a listed network counts as a proxy, so list the proxies
  and not the network of the clients. Without any list a peer with a public address is still taken for
  a client, even if it forwards.
- The requests, records and answers that carry a password, a hash of one or a link print none of it
  in `Debug` (`LoginRequest`, `RegisterRequest`, `PasswordChangeRequest`, `PasswordResetRequest`,
  `PasswordRecord`, `NewAccount`, `CheckedLogin`, `InvitationCreated`, `ResetLink`).

The tests: `crates/db/src/caller_tests.rs`, `accounts_tests.rs` and `second_factor_tests.rs`; the races
through the handlers with a held hashing slot in `crates/app/src/accounts.rs`; every route, and
requests that wait for the write lock while their credential ends, in
`crates/app/tests/integration/ended.rs`; for the proxy rule unit, property and regression tests, the
fuzz target `forwarded_for` and five seeds.

## Addendum: a token has to hold what it was let in with (2026-12-23, #334)

The verification of #327 left six points. The first narrows a limit that addendum accepted, the others
make it precise.

- **A write of a token is refused when the token may do less than at its authentication.** The check
  of #327 asked only whether the token was still there. A service account with `admin:users:write`
  could send `role: admin` for itself, hold the last byte back until an admin had demoted it, and so
  undo the demotion: a demotion keeps the tokens that still fit the new role. The credential handed to
  the store now carries the permissions the request was let in with (the token's scopes within the
  role of its account), and every write transaction compares them with what the token may do then.
  When one is missing, the answer is 403 "the API token of this request lost permissions while it
  ran" and nothing is written, a dry run included; sent again, the request is judged by what is
  left. *Every* permission counts, not only the one of the route: the store does not know the
  route, a check there cannot be forgotten by a new one, and the only cost is one repeated request.
  More permissions than before are no reason to refuse. Sessions need no such list, because a change of
  the role ends all sessions of the account in its own transaction. *Still not checked again:* the
  age of the step-up, which only runs out.
- **A login replaces only the session it presented.** It ended the previous session by its id. A login
  sent with a token that was rotated away meanwhile (a step-up in another tab, or by the owner after
  a theft) ended the rotated session. It is now selected by its id and the hash of the presented
  token, as in every other write.
- **A password change or a step-up that overlaps a login can fail although the password is right.** A
  login with outdated Argon2 parameters stores the same password under a new hash. A password change
  whose check began before that answers 401, and a step-up "wrong password"; both change nothing, and a
  retry works. It happens once per account after a change of the parameters. Accepted, because the
  comparison of the hashes is what makes both safe against a reset.
- **What the proxy rule cannot see.** An unlisted proxy in front of a listed one is recognised only
  when the listed one passes the chain in `X-Forwarded-For` on. Caddy does not by default: without
  `trusted_proxies` it drops the header it received and names its own peer, the outer proxy, which the
  app takes for the client. Nothing in the request tells the two apart. The README says what to
  configure: the outer proxy in the inner one's trusted proxies, and both in
  `STUFFCLOUD_TRUSTED_PROXIES`.
- **The development stack trusts Caddy and not its network** (corrects the A-03 addendum): Caddy has a
  fixed address outside the range Docker hands out, and only that address is listed, so another
  container of the stack cannot name a client.
- **The guard of the write transactions reads the directory** instead of a list of six files, knows the
  other ways to open a transaction, and a second test finds a function that locks the connection and
  writes without `Database::begin`. The two exceptions (the last use of a token, the audit row of a
  refused request) are named there.

The tests: `crates/db/src/caller_tests.rs`, `auth_tests.rs`; every route a token can write with, and the
request that waits for the write lock while its account is demoted, in
`crates/app/tests/integration/ended.rs`.

## Addendum: smaller corrections on sessions and refusals (2026-12-23, #342)

- **Corrects "both change nothing"** in the addendum before this one: a step-up that overlaps the login
  that stores the password under a new hash answers "wrong password" and *books a failure*, on the
  address and on the counts of the account, like any other. It cannot be told from a password that was
  changed meanwhile, and refunding it would make that case a free guess. The password change refunds,
  because its check of the old hash had succeeded. A retry works in both cases.
- **The session cap goes by the order in which the sessions were made** (their ids), not by the time of
  the login. After the clock was set back, sessions of the future counted as the newest, and a login
  that had answered 200 could lose its session at once.
- **A write refused because its token lost a permission is counted and audited** like a refusal by the
  guard: `stuffcloud_auth_rejections_total{reason="permissions_reduced"}` each time, and the audit row
  `access.denied` (`token`, `use:permissions_reduced`) at most once a minute per account, whatever the
  route or the token, so a token cannot fill the log with it.
- **Helpers that write take a `Transaction`**, so the compiler refuses a write on the plain connection.
  The audit row of a refused request goes through `Database::begin` too; the last use of a token is the
  one write that does not.

## Addendum: a lookup of a session never waits for a lock (2026-12-23, #348)

The lookup of a session writes in three cases: it records the last use (at most once a minute), deletes
an expired session, and withdraws a login or step-up from the future (#331). It waited up to 5 seconds
for another process that held the write lock, with the one connection of the app in its hands, so
everybody waited. Now it tries once, as the last use of an API token does (ADR 0023, addendum #337),
and when the write fails, for a lock or for any other reason, the read decides:

- **The last use is due:** the session is valid, the time stays as it was, the next request tries
  again. A session in use can therefore end by the idle timeout when nothing could be written for that
  long, less a minute (4 minutes with the shortest timeout, almost 8 hours with the default).
  Accepted: it ends too early and never too late, the person logs in again, and an instance that
  cannot write for minutes has a larger problem. Remembering the uses in memory would be a second
  source of truth for the end of a session.
- **The session has expired:** it is refused, each time. The row stays until a lookup or the periodic
  purge gets the lock, and that writes the audit row.
- **The login or step-up lies in the future:** it counts for nothing in this request. It could count
  later only when no lookup got the lock until the clock had caught up, which is the case of a
  session that nobody used in that time: #331 leaves that one alone too.

The app logs such a failure at most once a minute. Every other write of a session (login, rotation,
logout, reset) keeps the 5 seconds and is an error when it fails; none is skipped.

**The hash of a token is a type of its own** whose debug output is `TokenHash(<redacted>)`, so no struct
that holds one can bring it into a log.

## Addendum: where a refusal is recorded, and which writes skip the check (2026-12-23, #354)

- **A write refused for a lost permission is recorded where the check refuses it.** The addendum for #342
  says that every such write is counted and audited, but the routes of tokens and service accounts left no
  trace: their operations turn a database error into an answer of their own, and the record looked at the
  error. The handle of the caller now remembers the refusal (`Database::lost_permissions`), and
  `AppState::db_as` records it in the same blocking job: once per operation, a dry run included, and also
  when the client has hung up. The limits stay: each one in the metrics, one audit row a minute per
  account. The command line and anonymous requests have no caller to check and record nothing.
- **Corrects "the last use of a token is the one write that does not"** go through `Database::begin`:
  three do not. The use of a token is noted and a session is settled (touched, deleted, its proof
  withdrawn) during the authentication, when there is no caller yet, and the migrations run before
  anybody can ask for anything. The test of the sources now sees every function with a connection among
  its parameters, `&mut Connection` included, and lists these three with their reasons.

## Addendum: uses from the future, and writes that keep waiting (2026-12-23, #357)

- **A recorded use from the future is put right.** A session used while the clock ran ahead kept that time
  after the clock was corrected, and its idle timeout was longer by as much. A lookup now records the
  use also when the recorded one lies more than a minute ahead; the next requests write nothing. The
  same holds for the last use of an API token. A session that nobody uses until its recorded use is
  less than a minute ahead or past keeps the longer timeout: nothing tells that use from a real one.
- **A proof from the future: also for a session in use.** The addendum for #348 says that such a login or
  step-up can count later only for a session that nobody used meanwhile. It can also do so for one in
  use, when no lookup could write until the clock had caught up. It then counts for the step-up window
  from its own time on, and never while it lies ahead. Accepted for the same reason.
- **Two writes that a request could seem to do without keep the 5 seconds.** *The audit row of a refusal:*
  skipped, it is a refusal that nobody finds later, and the row is worth more than the wait. It is
  written at most once a minute per account, permission and rule, so it cannot hold the connection at
  every request. *The CSRF token that `GET /auth/session` binds* when the browser has no CSRF cookie:
  an answer with a token that is not bound would make every write of the page fail, and an error at once
  would break a page load for a lock that lasts milliseconds. A browser that gets the cookie does not
  come back for another one.
- **An operation that finds nothing changes nothing.** What is deleted or counted although the answer is a
  refusal is meant: an expired session and an expired sign-in challenge (they are dead themselves and
  nothing live hangs on them), and a wrong or blocked code (the count is the protection).

## Addendum: an audit row that could not be written (2026-12-23, #367)

- **The minute is given back when the row of a refusal could not be written.** The limit was used up before
  the write, so a lock of some seconds kept the refusals of that account and rule out of the log for a
  minute. The failed write now frees the key.
- **A pause for everybody takes its place**, because the minute is also what keeps the write from holding the
  one connection for 5 seconds at every request (addendum #357). After a failure no such row is tried for
  5 seconds, whatever the account and the rule. Then one refusal is the try; meanwhile, and until a row is
  written, the next pause runs, twice as long each time and at most a minute. While nothing can be
  written there is thus in the long run one try a minute in total, where it was one per account and rule.
  The first row that is written ends the pauses. A refusal during a pause is in the metrics, and the next
  one after it is audited. *Rejected:* only giving the key back (every request would wait for the lock),
  and rows that wait in memory (a second place for the log, lost at a restart).
- **The row of a failed login** (`login.failed`) had the same flaw and follows the same rule, with a pause of
  its own. It is still written in the background, after the answer is decided, so the answer and its time
  stay the same for an account that exists and for one that does not.
- **The row of a refusal by the guard is written in one job with its outcome**, so a client that hangs up
  neither loses the row nor keeps the key of a failed one.
- **Corrects "it ends too early and never too late"** in the addendum for #348: a session whose recorded use
  lies ahead, because the clock was set back, ends too late when no lookup can write that right.

## Addendum: the WebAuthn library (2026-12-23, A-04, #34)

Closes the first open point: the library is `passkey-auth`, behind the crate `crates/passkey`. The
comparison, what a passkey proves and what happens to it are in [ADR 0031](0031-passkeys.md).

## Addendum: a gap in the audit log is named (2026-12-23, #383)

- **One line of the log says that audit rows are missing.** In the pause after a failed write (addendum #367)
  refusals and failed logins are not even tried, and the log had only an "internal error" for the write
  before. Now an error line of `stuffcloud::security`, at most once a minute for both kinds together, says
  that the audit log has a gap and how many events at most it misses since the last such line. "At most",
  because the sampled count also holds refusals of an account whose row would not have been due. Who they
  were is not in the line; `stuffcloud_auth_rejections_total` counts them by reason.

## Addendum: gaps are counted to the end (2026-12-23, #395)

- The table of the limit holds 4,096 accounts and rules. When it is full, a new one gets no row. That is noted as a
  gap like a write that failed; whoever had a row within the minute is not missing.
- The first line about a gap says 1. What is missed after it is said when the pause ends (the next row that is
  written), after a row once the minute of the line is over, or with the periodic purge, every 10 minutes at
  the latest, and no longer only with the next gap. A restart loses a number that was not said yet.

## Addendum: another passkey library (2026-12-23, #34)

`webauthn-rs-core` with a strict reader of our own replaced `passkey-auth`, behind the same crate:
[ADR 0034](0034-passkey-library.md).

## Addendum: login through an OpenID provider (2026-12-23, #36)

The open point about the OIDC implementation is decided in [ADR 0043](0043-oidc-login.md).

## Addendum: what begins in the future is over, and a password that stops halfway (2026-12-25, #43)

**A session that begins in the future ends.** A session that was started while the clock ran ahead kept its
beginning after the clock was corrected, and with it an absolute timeout that was longer by the whole error. The last use and the
proofs were put right already (#331, #357), the beginning was not. The absolute timeout is the only limit of a stolen
session in constant use, so its age must be known.

- One rule, `starts_ahead` in `crates/core/src/session.rs`: a beginning **more than 60 seconds** ahead of the clock is over. Small
  corrections of a time service end nothing.
- It holds at every lookup and write (`Timeouts::evaluate`) and in the purge. The purge is needed: a session nobody uses would otherwise
  be valid again when the clock reaches its time.
- The same rule ends **invitations, reset links, challenges of a login and open set-ups of an authenticator app**. A reset link or an audit row from the future
  no longer holds the next reset mail back.
- **API tokens** are not affected: they have an end that somebody chose, or none, and no lifetime from their beginning.

**The side effect.** A clock that is far *behind* makes everything real look like the future. A host without a battery for its
clock may start in 1970: the purge at the start then ends **every session**, and deletes every open invitation, reset link,
challenge and set-up. Everybody logs in again, and invitations and links have to be made anew. No account, password, passkey or token is touched.
That is accepted: it costs a login, and the other way round a wrong clock would give time to a thief. A host without such a battery
should start the app after its clock is set.

*Rejected: setting the beginning to now.* It would give whoever holds the session a full new timeout. *Rejected: only refusing it
at the lookup*, because an unused session would come back.

This replaces "one that jumps back extends them until it catches up" in the accepted risks above.

**A right password that stops at the second step leaves a trace.** Whoever has the password of an account with a second factor, and stops when
asked for it, left nothing behind, although this is the best sign that a password is known. Now the
step writes `login.second_step_started` in its own transaction, with the account as actor. It is written for every right password, also when the
login is completed a moment later, because nobody knows yet; an admin looks for rows that no `session.created` follows. At
most one a minute per account, so nobody can fill the log with it. The answer of the login is the same as before.
