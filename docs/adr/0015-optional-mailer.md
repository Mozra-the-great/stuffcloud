# ADR 0015: The optional mailer

- Status: Partly superseded by [ADR 0026](0026-step-up-for-mail-and-sign-up-settings.md)
  (decision 1 in part: writing the `smtp` group needs a fresh step-up of a browser session, never
  a token; and the "no escalation" reasoning of the first negative consequence; the rest stays
  accepted), and by [ADR 0042](0042-notices-of-tokens-and-their-delivery.md) (decision 4, the places of the mails)
- Date: 2026-11-26
- Decided in: issue [#40](https://github.com/Mozra-the-great/stuffcloud/issues/40) (A-10),
  [SPEC 6](../SPEC.md#6-users-roles-and-authentication) ("E-mail is optional infrastructure",
  "Password reset"), [SPEC 10.2](../SPEC.md#102-resources-and-write-semantics)
- Supersedes: nothing. It fills the gap that decision 7 of [ADR 0005](0005-auth-model.md) ("e-mail is
  optional infrastructure") and decision 4 of [ADR 0010](0010-api-first-and-configuration-as-code.md)
  ("secrets are references") leave: how mail is sent, what is queued, what is said. The write-only
  secrets of the ADR 0010 addendum ([#152](https://github.com/Mozra-the-great/stuffcloud/issues/152))
  are not part of it.

## Context

SPEC 6 says e-mail is optional: without SMTP there are no reminders and no self-service reset, an
admin hands out reset links (A-03). With SMTP "the account asks for it itself". #40 asks for the
SMTP configuration with TLS, templated German and English mails, a queue with retry and back-off,
feature flags that degrade gracefully, a mail catcher for tests and, as the acceptance criterion,
the password reset mail in the dev mailbox.

Three things make this more than a client library. A reset mail carries a one-time token that the
database keeps only as a hash. The request for a reset is anonymous, so it is a way to learn which
accounts exist and a way to send mail to a stranger. And the app has to run with no mail at all.

## Decision

1. **The configuration is the settings group `smtp`** (SPEC 10.2: `GET`/`PUT`/`DELETE
   /api/v1/settings/smtp`, `admin:settings:read` to read and `write` to change, ETag, dry run, part
   of the bootstrap file and later of the declarative file). A group that was never written means
   "no mail". Fields: `host`, `port`, `security` (`starttls`, `tls`, `none`), `username`,
   `password`, `from`, `from_name`. `GET /api/v1/features` (public) says `{"mail": true|false}`, so
   a client can offer "forgot your password?" or say why it does not.
2. **Transport security.** `starttls` upgrades before anything else is sent and **requires** the
   upgrade; `tls` wraps the connection from the first byte; `none` is plain text for a local mail
   catcher and is refused together with a username and password: credentials never travel
   unencrypted. The server's certificate and name are checked against the system's root
   certificates (`SSL_CERT_FILE` for a private CA). TLS is `rustls` with the `ring` provider
   (Apache-2.0 AND ISC); `native-tls` would need OpenSSL in a distroless image, `aws-lc-rs` brings
   the `OpenSSL` licence, which is not on the allow list. The client is `lettre` (MIT) in the new
   crate `crates/mail`, with the message builder, the transport and a recording transport for tests.
3. **The password is a reference, for now.** `{"ref": "STUFFCLOUD_SECRET_SMTP"}` names a variable of
   the deployment configuration (or, with `_FILE`, a file); only names with the prefix
   `STUFFCLOUD_SECRET_` are accepted, so a setting cannot name another variable of the process. The
   shape is the tagged secret of the ADR 0010 addendum, of which only `ref` exists until #152 adds
   `value` and `stored` without changing what is written here. A secret written where a reference
   belongs is refused with a fixed sentence: the error never repeats it. The secret is read when a
   mail is sent, never stored and never logged.
4. **The queue is in memory, on purpose.** A durable queue would have to keep the token (or the
   message) in clear text next to a database that stores tokens only as hashes. The queue holds what
   the person typed (login name or address, language) and nothing secret; the token is made when the
   job runs and lives in memory until the mail is delivered or given up. At most 4 mails are in
   flight and 64 requests wait; a full queue answers `429` with `Retry-After`. A restart drops what
   waits and the person asks again. The settings are read again for every attempt.
   At most 4 mails talk to the server at once; a mail that waits for its next attempt holds no such
   place, so addresses that the server keeps deferring (a stranger can register them) take at most
   64 of the places in the queue and cannot stop other mail.
5. **Retries.** A transient failure (connection, timeout, TLS, a 4xx answer) is tried again after 15
   seconds, 1 minute, 5 minutes and 15 minutes; a rejection for good (5xx, a refused login), a
   message that cannot be built and the end of the schedule give the mail up. The last attempt is
   21 minutes after the first, well inside the 60 minutes a reset link lives.
6. **Asking for a reset link by e-mail** is `POST /api/v1/auth/password-reset/request` (public, with
   the CSRF checks of every anonymous write): `{"login": name-or-address, "language": "de"|"en"}`.
   - The answer is `202` with no body for every login name or address, whether or not it names an
     account, an admin, an account without an address or a service account; the work happens after
     the answer, so even the time does not tell. Without mail it is `409 mail-not-configured`, which
     depends on the instance only.
   - The client address is throttled for every request (5 free, then waits up to an hour), and an
     account gets at most one token per 5 minutes and three mails an hour, whoever asks; an
     admin's link that is still valid is never replaced. So the endpoint cannot be used to flood a
     mailbox, and a link in a person's inbox can be voided by a stranger only three times an hour
     (not more, however many addresses the stranger asks from).
   - The mail goes only to the address stored for the account, never to one from the request.
   - **Admin accounts get no link by mail** (the host command `stuffcloud-app reset-link` stays their
     way, as in #147): a hijacked mailbox would otherwise be enough to take over an admin account.
     This is a default the owner can change (one line in `db::issue_password_reset_for_mail`).
7. **The mail** is plain text, in German or English, with no HTML part, no image, no tracking link;
   the only link is the reset link, with the token after `#` so it never reaches a server log or a
   `Referer`. Headers cannot be injected: addresses are `Email` values (visible ASCII, one `@`), the
   sender's name is checked for control characters and `<>"\` when the settings are written and
   encoded by the message builder, the subject is a fixed text, and `Message-ID` and `EHLO` use the
   domain of the sender address, never the name of the host. `Auto-Submitted: auto-generated`
   (RFC 3834) keeps vacation replies out.
8. **Logs and metrics name no one.** A line says `sent`, `retry` or `failed`, the kind of failure and
   the SMTP status code; never an address, a name, a token or what the server said (that text may
   repeat the recipient). `stuffcloud_mail_deliveries_total{result}` counts the same words (and `expired`, ADR 0046). The
   counters can be correlated with a request on a quiet instance; `/metrics` is not routed to the
   public listener (Caddyfile) and must stay that way.
9. **Test mode** is Mailpit in the dev compose (`mailpit:1025`, UI at `mail.localhost`): the dev
   bootstrap file sets the `smtp` group up for it and opens sign-up, and the smoke test registers an
   account, asks for a reset mail, reads it in Mailpit and redeems the link.

## Consequences

- Positive: the app runs without mail and says why; with mail, the reset flow works by itself and
  tells nothing about which accounts exist; no secret and no token is stored or logged because of
  mail; mail is a normal settings resource (API, dry run, ETag, bootstrap, later `plan`/`apply`).
- Negative: whoever has `admin:settings:write` can point `host` at a server of their own and keep
  the reference, so the app logs in there with the operator's SMTP secret; that role can already
  issue reset links for every non-admin account, so it is no escalation, but a deployment that
  wants the host pinned has to do it outside the settings (a later addition, with #152's binding
  rule `secret-needs-reentry`). The same role can aim `host` and `port` at internal addresses; only
  the kind of failure and the status code come back, in logs and metrics.
- Negative: a mail that waits in the queue is lost on a restart; a person who is mailed at the
  moment of a restart asks again. The password cannot be set through the API until #152; an
  operator sets a variable or a file. An operator behind a private CA sets `SSL_CERT_FILE`. The
  dependency tree grows by `lettre`, `rustls`, `ring`, `rustls-native-certs` and a few small
  crates (all on the license allow list); `ring` compiles C and assembler, which the CI runners and
  the build image have.
- Follow-ups: [#152](https://github.com/Mozra-the-great/stuffcloud/issues/152) (write-only SMTP
  password), [#141](https://github.com/Mozra-the-great/stuffcloud/issues/141) (the account UI: a
  "forgot your password?" page that reads `GET /api/v1/features`), the reminder before a site
  expires (SPEC 8.2) reuses the queue with another kind of job, and the CLI commands for the
  `smtp` group and the reset request come with the `cli` crate (SPEC 10.5).

## Alternatives considered

- **Environment-only SMTP configuration:** simplest, but it is the one setting that could not be
  managed through the API (ADR 0010 decision 1) and would need a restart to change.
- **A durable outbox table:** survives restarts, but stores the token in clear text (or encrypted
  with a key the app holds, which is #152's problem and not worth it for a 60-minute token).
- **`native-tls` or `aws-lc-rs` for TLS:** OpenSSL in a distroless image, or a licence that is not
  GPL-compatible; `rustls` with `ring` has neither problem.
- **A hand-written SMTP client:** fewer dependencies, but the protocol, the TLS upgrade and the
  encodings are exactly where an injection or a downgrade hides; `lettre` is maintained for it.
- **Telling the client whether the account exists** ("no such account", "no address on file"): the
  convenience is not worth turning the endpoint into an account oracle.
- **Mailing admin accounts too:** the SPEC's sentence "the account asks for it itself" can be read
  that way; refused by default because the break-glass admin has the host command and a stolen
  mailbox should not be enough for the account that can do everything.

## Addendum: the `ring` provider stays, post-quantum is a residual risk (2026-12-09, #276)

rustls 0.23.48 (2026-12-03) deprecates `rustls::crypto::ring::default_provider()` ("no support for
post-quantum algorithms") and makes `aws-lc-rs` prefer `X25519MLKEM768`; lettre 0.11.26 deprecates
its `ring` feature for the same reason ("switch to a provider that has it, like `aws-lc-rs`"). This
addendum records what that means for decision 2; it changes none of the decisions above.

- **What rustls offers instead.** There is no other `ring` constructor: the deprecated function is
  the only way to build a `ring` `CryptoProvider` (its `Ring` key and random source and its
  signature algorithm table are private), and the way forward the maintainers name is `aws-lc-rs`.
  What stays supported is the selection by crate feature: with exactly one of `ring` and `aws_lc_rs`
  enabled, `ServerConfig::builder()` and `ClientConfig::builder()` take the provider the features
  name (rustls does that inside its own code, where the deprecation is silenced). `lettre` does
  the same: it uses the process default if one is installed and its own `ring` provider otherwise.
- **Product: the SMTP client keeps `ring`.** Nothing in the product calls the deprecated function:
  `crates/mail/src/smtp.rs` goes through `lettre`, which builds the provider itself, so there is
  nothing to change and no warning to silence. A move to `aws-lc-rs` was weighed and postponed
  ([#277](https://github.com/Mozra-the-great/stuffcloud/issues/277)): it adds a large C and
  assembler code base to every build (CI runners, the build image, a distroless `cc` runtime) for a
  connection whose exposure is small (see the residual risk), and a licence check and a superseding
  ADR with it. The reason in decision 2 and in the alternatives, that `aws-lc-rs` brings the
  `OpenSSL` licence, is outdated: crates.io lists `aws-lc-sys` 0.47.0 as `ISC AND (Apache-2.0 OR
  ISC) AND Apache-2.0 AND MIT AND BSD-3-Clause AND ...`, all of them on the allow list. That
  metadata is not verified against the crate's `LICENSE` files here; #277 does it before any move.
  The move becomes necessary when a rustls or lettre release removes the `ring` provider or the
  feature; then `lettre` is built with `aws-lc-rs` (or `rustls-no-provider` and a provider installed
  at start-up) and a new ADR supersedes decision 2's choice of provider.
- **Tests.** The fake SMTP servers of `crates/mail/tests/transport/tls.rs` build their
  `ServerConfig` with `ServerConfig::builder()`, i.e. with the provider the crate features name
  (`ring`, the only one in the tree), which is also what the client under test uses. STARTTLS and
  TLS from the first byte are covered as before. The deprecated function is called nowhere in the
  repository and nothing is allowed or expected for it (never `#[allow(deprecated)]`).
- **Residual risk: no post-quantum key exchange on the SMTP hop.** `rustls` with `ring` offers
  P-384, X25519 and P-256 (since 0.23.48 in that order); a recording of the session could be
  decrypted once a quantum computer can break those curves. What such a recording holds: the
  relay's username and password (`AUTH`, only ever sent inside TLS, decision 2) and the mail, whose
  token (one time, valid 60 minutes) is useless long before then; the mail text
  also rests in the relay's mailbox in clear anyway. So the one asset with a long life is the
  relay password. It is a reference to the deployment's configuration (decision 3), so an operator
  rotates it without a deploy, and a dedicated sending account at a relay on the host or the LAN
  (the usual case for a self-hosted instance) keeps the hop off the open internet. A recording also
  keeps personal data for good, though no secret: the relay username, the recipient's e-mail
  address (envelope and `To`), and the login name and the instance's address in the text (the reset
  link's host comes from the configuration). Operators should therefore rotate the relay password
  regularly (every password ever sent is open once the curves fall) and restrict the sending
  account at the relay (fixed sender address, allow-listed source). The hop from the relay to the
  recipient's mail server is outside the instance's control and usually only opportunistic TLS; for
  the mail content it is the larger risk. `deny.toml` bans `aws-lc-sys`, `aws-lc-rs` and
  `openssl-sys`, so no other provider can join the tree unnoticed before #277. The visitors'
  TLS is not affected: rustls is used by the mailer only (`cargo tree -i rustls`), the edge is
  Caddy.
- **Dependency updates.** The updates of `lettre` 0.11.26 (a security release: SMTP command and
  header injection, addresses, TLS URL parameters), `rustls` 0.23.48 and `sha2` 0.11.3 come with
  this change; the floor of `lettre` in `Cargo.toml` is raised to 0.11.26.

## Addendum: the password as a write-only value (2026-12-23, #152)

Decision 3 is completed as it announced: the password of the `smtp` group is a reference, or a
write-only value that is stored encrypted (ADR 0010, addendum "how write-only secrets are built").
It is bound to `host`, `port` and `security`: whoever changes one of them enters the password again, and a
change made in the database makes it unusable (`security` and the second half since #366, ADR 0010,
addendum "a stored secret is bound to its server"). A stored password that cannot be opened turns mail off, and a queued mail that needs it is not retried.

## Addendum: the provider of the test servers (2026-12-23, #411)

rustls 0.23.49 also deprecates `ServerConfig::builder()` and `ClientConfig::builder()`, the selection
by crate feature that the addendum of 2026-12-09 relied on in the tests; what stays is
`builder_with_provider()`. The provider itself does not change.

- **Product:** nothing changes. `lettre` names its `ring` provider in `builder_with_provider()` already.
- **Tests:** the fake SMTP servers of `crates/mail/tests/transport/tls.rs` put the `ring` provider
  together from the parts rustls exports (cipher suites, key exchange groups, key loading) and take
  their randomness from `getrandom`. `ring::default_provider()` is still called nowhere, and nothing
  is allowed or expected for it. The servers no longer install a process-wide provider as a side
  effect, so the client under test uses the one `lettre` builds itself, as in the product.
