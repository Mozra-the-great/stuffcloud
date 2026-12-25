# ADR 0043: Login through an OpenID provider

- Status: Accepted; partly superseded by [ADR 0054](0054-links-and-lost-logins.md) (what linking asks of the provider)
- Date: 2026-12-23
- Decided in: issue [#36](https://github.com/Mozra-the-great/stuffcloud/issues/36), [SPEC 6](../SPEC.md)
- Fills the open point "OIDC" of [ADR 0005](0005-auth-model.md). Supersedes one row of the resource table of
  [ADR 0010](0010-api-first-and-configuration-as-code.md): the group mapping is no resource of its own (decision 9).
- Follows [ADR 0020](0020-second-factor-and-step-up.md) (step-up), [ADR 0033](0033-account-administration.md) and
  [ADR 0037](0037-former-admins.md) (roles, the last usable admin), [ADR 0036](0036-refusals-name-the-token.md),
  [ADR 0039](0039-attempts-of-a-session.md) and [ADR 0040](0040-notices-of-sign-in-changes.md) (audit, notices)

## Context

People log in with an account of the operator's own identity provider; authentik is the tested one. What comes back
passes through the browser of whoever started it, so everything in it is untrusted until a signature says otherwise.
A mistake here opens other people's accounts.

## Decision

### Library

1. **The signature is checked by `jsonwebtoken`** (major 12, `rust_crypto`, no default features), used only by the crate
   `stuffcloud-oidc`. It is asked for the signature alone: `exp`, `aud` and the rest are off, because the library reads the
   clock itself and takes a list of audiences that has others in it. **Header, claims, key set and discovery document are
   read by our own strict reader** (no name twice in an object). The crate is pure: no connection, clock, randomness or storage.
   No exception in `deny.toml` is needed. The HTTP client is `hyper` (HTTP/1) over the `rustls` with `ring` we already have; the
   `ring` provider is put together from its public parts, because rustls deprecates the ready-made one (ADR 0015).

### Flow

2. **Authorization code with PKCE S256.** `state`, `nonce` and the verifier are 32 random bytes each. The open login lives
   in memory: single use (a wrong answer uses it up too), 10 minutes, bounded in number and per client address, gone when the
   settings change. It is bound to the browser by a `__Host-` `HttpOnly` cookie of its own, whose hash is in the entry, and
   to its purpose: log in, link (with the session that asked) or step-up (likewise).
3. **The redirect URI is `<app address>/login/oidc`**, from the configured app address, never from a header. It is a page of the web
   app; it posts `state`, `code` and `iss` to the API, so the usual `Origin` and CSRF rules hold and no `GET` changes
   anything. `iss` must be the issuer when it is there, and has to be there when the provider announces it (RFC 9207).
4. **The ID token** is taken only when: it is signed with RS256 (RSA of 2048 to 4096 bits, exponent 65537) or ES256 by a key of the
   provider, never `none` or HMAC; `typ` is missing or `JWT`, and there is no `crit`; `iss` is the issuer letter by letter; `aud`
   is our client id and nothing else, `azp` missing or the same; the `nonce` is the one of this login; `exp` has not passed
   and `iat` is neither before the login began nor in the future, with 60 seconds of skew; `sub` is 1 to 255 visible ASCII
   characters. The access token is not read, and the userinfo endpoint not called.
5. **Keys** are kept in memory and read again when a token names one we do not have, at most once a minute whatever strangers
   send. A token without a key id is checked only when exactly one key fits.
6. **Requests go only to the origin of the issuer.** A discovery document that names an endpoint elsewhere is refused.
   `https` only, except on `localhost`; no redirects, no proxy, a timeout, 64 KiB for an answer (256 KiB for the key set),
   few at once. A failed discovery is remembered for a short while, so strangers cannot make the server ask again and again.
7. **A stranger learns** that single sign-on is on and the name of its button. Every login that fails is the same `401`; a provider
   that does not answer is `503`. The reason is in the log, the metrics and the audit log, as one of our own words.

### Settings

8. The settings group **`oidc`** is a resource like `smtp`: `name`, `issuer`, `client_id`, `client_secret` (a secret field bound to
   `issuer`; `null` for a public client), `scopes`, `provisioning`, `groups_claim`, `roles`. Never written means off. Writing
   it needs `admin:settings` and a fresh step-up.
9. **The mapping is the list `roles` in that group**, not a resource per group: issuer, claim and mapping are only right together,
   and this way they change in one step with one `ETag`.

### Accounts

10. **A person is issuer and subject**, stored together. Never the e-mail address or the name: both can be given to somebody else.
    A new issuer therefore opens no account that was linked with the old one.
11. **`provisioning`**: `create` makes an account at the first login, `linked-only` refuses it. It does not depend on the sign-up
    mode, which is about local registration. The login name comes from `preferred_username`; when it is taken or no login name, the
    person chooses another one, and is told to log in and link if the account is theirs. **Nothing is ever linked because a
    name or an address is the same.** An address is stored only when `email_verified` is `true` and nobody has it.
12. **Linking and unlinking** need a fresh step-up and are audited; each is a change of a way to log in with a notice kind of its
    own (ADR 0040). One identity per account and issuer. The last way in cannot be removed; an identity of another issuer than
    the configured one is no way in.
13. A **disabled** account gets the same `401`. An account without a password gets no reset link by mail; an admin or the
    host can still issue one.
14. **Roles.** Without `roles` the provider says nothing about them. With at least one, every login through the provider sets the role
    before the session starts: the highest of the person's groups, `user` without one or without the claim. A claim that is
    neither a text nor a list of texts refuses the login. A demotion is the one of ADR 0033 and 0037, with all it ends.
    What the login sets is audited as done by `user:<id>/provider`.
    When it would take the last usable admin, the login is refused and audited; the role stays, and so does the login with the password.
15. **No local second factor** is asked for after a login through the provider: that is the provider's to demand, and
    linking needed the local one. The owner confirmed this on 2026-12-24. The session keeps the time of that proof, so it counts as a step-up only when `auth_time` is within the step-up window.
    A step-up through the provider asks for a new login there (`prompt=login`, `max_age=0`) and is refused when `auth_time`
    does not show one; so an account without a password has a step-up too.

### Break-glass

16. **Nothing in `oidc` turns the login with a password off**, and neither does the sign-up mode `oidc-only`. A usable admin is one
    with a password (ADR 0033), and the last one can be neither disabled nor demoted, so somebody gets in when the
    provider is down. A single local admin can be disabled while another usable one is left.

## Consequences

Positive
- One crate new to the lockfile (the shipped tree grows by seven; the others were there for tests), no native library.
- What a wrong provider, a wrong set-up and a stranger can cause is small and tested without a network.

Negative
- Our own reader of tokens is code to look after; the crate, its fuzz target and its fake provider exist for that.
- A provider with endpoints on several origins, or that signs only with other algorithms, does not work.
- Whoever leaves a group or is blocked at the provider keeps running sessions and API tokens until the next login through the
  provider or until an admin acts, and with a password can still log in here with the old role.
- An operator who moves the provider to another address links the accounts again.

## Open points

- Waits for the owner's confirmation and is built as decided here: whether "the break-glass admin can be disabled" means more than
  decision 16. A switch that turns all local passwords off is not planned.
- Logout started by the provider (back-channel logout) is not built.
- Built so far: the checks, the storage, the API and the host commands ([docs/OIDC.md](../OIDC.md)). The web pages and the test
  against authentik follow in #36; without them only a client of the API can finish a login.

## Alternatives considered

Measured on 2026-12-23 against our `deny.toml`:

- **`openidconnect` 4.1**: does the whole flow. Brings `rsa` 0.9 (RUSTSEC-2023-0071) and the unmaintained `chrono`
  (RUSTSEC-2026-0543). Two exceptions; rejected.
- **`openid` 0.27**: brings `aws-lc-rs`, a native library. Rejected. **`biscuit` 0.8**: `chrono`. Rejected.
- **`compact_jwt` 0.6**: needs `crypto-glue`, which is allowed only below the WebAuthn library (ADR 0034). Rejected.
- **`jwt-simple` 0.15**: passes, but is used far less. Rejected.
- **Only RustCrypto, no JOSE library**: one dependency less, but the encoding of signatures and keys would be ours too. Rejected.
- **A `GET` callback in the API**: a state-changing `GET` outside the CSRF rules, with the code in access logs. Rejected.
- **An encrypted cookie instead of memory**: cannot be single use. Rejected.
- **Linking by a verified e-mail address**: whoever controls the provider's address field takes over accounts, an admin's too. Rejected.
- **Endpoints anywhere**: the client secret would go wherever a document says. Rejected.

## Addendum: what the check after the merge found (2026-12-24, #448)

- **A refusal of the token endpoint is about the browser only when it says `invalid_grant` or `invalid_request`** (completes 7). Every
  other one, `invalid_client` above all, is a `503` with the reason in the log, because a secret that was changed at the provider is
  nobody's guess. Attempts without a verdict have a count of their own per client address (20 free, then up to a minute), which holds back
  only the login through the provider. Before, they counted with the wrong passwords and could lock out the admin of decision 16.
- **A ticket for the choice of a name makes an account or nothing** (completes 11 and 14). What it holds is up to ten minutes old, so it is
  refused once the person has an account, and never sets a role there.
- **The number of a link is never given again** (migration 23), because the audit log names a link by it.
- **`http` goes to a loopback address only** (completes 6): the name is resolved first, since a resolver may ask the DNS for a name below
  `.localhost`.
- The provider must send a `sub` that it never gives to a second person; the guide says how to see that.
- A key that the provider took back is accepted for up to an hour; a restart ends that at once. A shorter time would make every login
  depend more on the provider, for a case in which the operator acts anyway.

## Addendum: what a real authentik showed (2026-12-24, #36)

The CI job `authentik` logs people in through a real authentik (`compose.authentik.yml`). It proved the set-up in the guide, and one fault:

- **A step-up asks with `max_age=60` instead of `max_age=0`** (completes 15). authentik asks for the password because of `prompt=login` or
  `max_age=0` only the first time in one of its sessions; from then on it answered with the old login, and every further step-up was
  refused until the person logged out there. It does look at any other age. 60 seconds are the clock tolerance within which `auth_time`
  is taken anyway, so nothing older is accepted than before, and `prompt=login` still asks every other provider.

## Links

- `crates/core/src/oidc.rs`, `crates/core/src/oidc_login.rs`, `crates/oidc/`, `crates/db/src/identities.rs`,
  `crates/app/src/oidc_api.rs`, `crates/app/src/single_sign_on.rs`, `fuzz/fuzz_targets/oidc.rs`
- For operators: [docs/OIDC.md](../OIDC.md)
- OpenID Connect Core 1.0 and Discovery 1.0, RFC 6749, 7636, 8725, 9207

## Addendum: the web pages of the login (2026-12-24, #36)

This replaces the last of the "Open points" above: a login can now be finished in the browser, not only by a client of the API.

- The login page shows the button only when `GET /features` has a name for it. `/login/oidc` finishes the login and asks for a
  login name; what stays in the browser is in the addendum of [ADR 0028](0028-session-in-the-browser.md).
- When the answer to the finishing request is lost, the page asks for the session before it says anything: the login may have worked.
- A login name that somebody has is refused with the field code `taken`, like at the registration, and not with `invalid_value`.
- The account page (link, unlink, step-up), the settings page and the test against authentik follow.

## Addendum: the web pages of the linked account (2026-12-24, #36)

- `/account/provider` links and unlinks; the menu of the account leads to it only when `GET /features` has a name (the
  account page also names it below the last changes, when there are any, with or without a provider: addendum of [ADR 0054](0054-links-and-lost-logins.md)). Unlinking the only way in is
  refused with the reason and what to do first.
- Whoever has to confirm the session can do it at the provider, when their account is linked with the one of the settings. That leaves the
  page, so the change is not kept: the visitor starts it again, within the five minutes of the step-up. Keeping it would mean to write
  what somebody was about to do, a new password among it, into the storage of the browser.

## Addendum: the settings page (2026-12-24, #36)

The settings page is `/admin/single-sign-on`. The groups of each role are a field of their own, one group per line, so the order of `roles`
is always admin, moderator, user after a change there; it has no meaning.

## Addendum: who is locked at the provider stays here (2026-12-25, #43)

- **The Consequences name running sessions, API tokens and the password; passkeys belong there too**, and they have no end. Whoever is
  removed at the provider, or loses a group there, goes on with every way in that the account has here and with the role it had, an admin's
  too, until an admin disables the account. Service accounts and what the person knows of their secrets stay even then.
- The guide has a section of its own for it, [When somebody leaves](../OIDC.md#when-somebody-leaves), with the steps in their order. A test
  fixes both halves: an admin by a group logs in with a passkey a year later, and nothing of it works after the account was disabled.
- **Not decided**: whether a role above `user` that the provider gave should count only for some days without a new login through it. It would
  close the gap without anybody's help, and could take the role from every admin while the provider is down for longer.
  The owner decides; nothing built here is in the way.
- **Decision 15, the reason.** "Linking needed the local one" does not hold for an account that the provider made and that turned on a second
  factor here later. The decision stays for the other reason: it is the provider's to demand one. `acr` and `amr` are not read, and the
  guide says so.
- **The table of open logins is fair** when it is full: whoever has most of it open makes way (addendum of
  [ADR 0031](0031-passkeys.md)).
