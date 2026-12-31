# API problem types

Every error of the stuffcloud API is an RFC 9457 problem document
(`Content-Type: application/problem+json`, [ADR 0010](../adr/0010-api-first-and-configuration-as-code.md)
decision 3). The `type` member is the URL of one section below and never changes for a kind of
problem; `title` is the same for every occurrence, `detail` explains this one.

```json
{
  "type": "https://github.com/Mozra-the-great/stuffcloud/blob/main/docs/api/problems.md#validation-failed",
  "title": "Validation failed",
  "status": 422,
  "detail": "2 invalid fields",
  "errors": [
    { "pointer": "/names/1", "code": "invalid_value", "detail": "\"Docs\" is not a site name that can be reserved: ..." },
    { "pointer": "/extra", "code": "unknown_field", "detail": "unknown field \"extra\"" }
  ]
}
```

Clients branch on `type` (or `status`), never on `title` or `detail`. Error responses that do
not come from a known kind use `type: about:blank` with the status's reason phrase as title.

<a id="bad-request"></a>
## bad-request (400)

A header or query parameter is invalid: a malformed `If-Match` / `If-None-Match`, a header that
is not visible ASCII, an unknown or repeated query parameter, or a `dry_run` value other than
`true` / `false`. Unknown query parameters are refused so that a misspelt `?dryrun=true` never
turns into a real write. So is a body that breaks off before its end.

<a id="malformed-body"></a>
## malformed-body (400)

The request body is not JSON. `detail` carries the parser's message.

<a id="unauthenticated"></a>
## unauthenticated (401)

The request needs authentication: the client is anonymous (the session cookie is missing,
unknown, expired or ended) and the operation needs an account. The `detail` names the
permission the operation needs. It is also the answer to an `Authorization` header that is not
exactly one well-formed `Bearer` token (a `Bearer` without a credential, a bad character, a
credential over 512 bytes, or several `Authorization` headers): such a request is never
treated as anonymous. `EditLink` carries the edit link of a text (ADR 0069): one that opens no text
gets this answer too, always with the same `detail`, and one that does is good for the two operations of
`/api/v1/edit-link/text` only. `SiteKey` carries the key of a site without an account (ADR 0083) in the same way, for the operations of
`/api/v1/anonymous-site`. Other schemes (`Basic`, ...) are ignored. A well-formed `Bearer` value
that is no live API token (A-08, ADR 0023: not a secret at all, never issued, revoked, rotated
away or expired) gets the detail "the bearer token is not a valid API token (unknown, revoked or
expired)"; the request never falls back to the session cookie, and every request looks the
token up again, so a revoked token fails at its next request. A token that creates, changes or
rotates a token and is revoked, rotated or expires while that request runs gets "the API token of
this request was revoked, rotated or has expired while it ran" (#317): the write selects the token
by its id and the secret the request carried, in the same transaction, and does nothing. A token that
is still there but lost a permission meanwhile gets [forbidden](#forbidden).

<a id="invalid-credentials"></a>
## invalid-credentials (401)

`POST /api/v1/auth/login` failed. The answer is the same, byte for byte and after the same work
(one Argon2id check), whether the login name or address is unknown, the account is a service
account or has no password, or the password is wrong, so it does not tell which accounts exist.
Repeated failures are throttled ([too-many-requests](#too-many-requests)).
`POST /api/v1/auth/passkey` (and its `/options` with a challenge) answers every failure the same way
too, with the detail "the passkey was not accepted or the sign-in has expired; try again": an unknown
passkey, a wrong signature, origin or relying party, a missing user verification, a counter that went
back, and a ceremony that is unknown, answered or older than five minutes (ADR 0031).

<a id="forbidden"></a>
## forbidden (403)

The client is authenticated but the access policy refuses the operation (A-07, SPEC 6;
`docs/api/permissions.md` lists every operation with its requirement). The `detail` says why:
the role of the account does not have the permission, the API token has no scope that grants it
(a token never has more than its owner), the caller is a service account's session (service
accounts use tokens only), or the operation needs a browser session and a token was used. The
refusal of an authenticated account is written to the audit log. API tokens (ADR 0023) add two
refusals of the handler: a token asked for scopes it does not have itself ("the issuer does not
have ... itself; a token can only grant scopes it has"; a session may grant only what its account
may do), and an admin asked to issue or rotate a person's token (an admin issues tokens for
service accounts only). A token changes (`PUT` on an existing token) or rotates only itself and
the tokens it made, directly or through others, also through the admin routes ("a token changes
or rotates only itself and the tokens it made", #317, ADR 0025 addendum). A token that lost a
permission while its request ran (its scopes were narrowed, or the role of its account was lowered)
writes nothing on any route, a dry run included: "the API token of this request lost permissions while
it ran ..." (#334, ADR 0005 addendum). Send the request again; it is then judged by what the token may
do now. A token whose expiry was brought forward meanwhile grants no later one than it has then ("the
API token of this request no longer holds what the token asks for ...", ADR 0025 addendum).

<a id="step-up-required"></a>
## step-up-required (403)

The operation changes how the account is protected (the second factor, its recovery codes, the password),
issues a reset link for an account (ADR 0025) or writes the `smtp` or `signup` settings group (ADR 0026), and
the session has not confirmed its password or a passkey recently (A-05, ADR 0020). A session counts as
confirmed for five minutes after the login and after each `POST /api/v1/auth/step-up`. Send
that request with the password (and a code of the second factor, if the account has one), or
confirm a passkey (`POST /api/v1/auth/step-up/passkey/options`, then
`POST /api/v1/auth/step-up/passkey`; ADR 0031), then repeat the operation. Adding or removing a
passkey needs it too. An API token never passes it: these operations need a browser session.
Creating, changing and rotating an API token (ADR 0023) also need a confirmed session when a
browser session sends them; an API token with the scope `tokens:write` (or `admin:tokens:write`)
needs none, but it never grants more than it has.

<a id="second-factor-setup-required"></a>
## second-factor-setup-required (403)

This instance asks a second factor of the account (settings group `second-factor`, ADR 0077), its password alone
logs in, and it has neither an authenticator app nor a passkey. Set one up in a browser session
(`POST /api/v1/account/totp` and `.../confirm`, or `POST /api/v1/account/passkeys/options` and
`POST /api/v1/account/passkeys`), then repeat the request; nothing was changed. Until then the account can read its
own state, confirm its password, log out and delete itself, and its API tokens reach public routes only; they work
again afterwards. [permissions.md](permissions.md) lists the routes that stay open. `GET /api/v1/auth/session` says it
beforehand (`second_factor_setup_required`). The `detail` for an API token only says that its owner has to log in in a browser.

<a id="second-factor-overdue"></a>
## second-factor-overdue (403)

The account needs a second factor, and the time for setting one up is over (`deadline_days` of the settings group
`second-factor`, ADR 0080). It is locked until an admin releases it (`POST /api/v1/admin/users/{login}/second-factor/release`,
or `stuffcloud-app user release <login>` on the host); then it has the whole time again. A login answers this only after the right
password or a login at the provider, and starts no session. A session from before can only log out
(`DELETE /api/v1/auth/session`, and `/api/v1/auth/sessions` without `revoke_tokens` and `end_edit_links`); `GET /api/v1/auth/session` says it (`second_factor_overdue`).
Nothing was deleted, and the sites of the account stay online. An API token of the account gets
[second-factor-setup-required](#second-factor-setup-required), as before the end.

<a id="provider-login-required"></a>
## provider-login-required (403)

The API token belongs to an account that logs in through the sign-in provider only (`PUT /api/v1/admin/users/{login}/sign-in`, ADR 0081), and
its owner has not logged in there for as long as the settings group `provider-only` allows (`access_days`, 7 by default). The token was not revoked:
it works again as soon as the owner logs in through the provider in a browser. Until then it reaches public routes only. Automation that must not
wait for a person belongs to a service account.

<a id="second-factor-locked"></a>
## second-factor-locked (403)

The authenticator app of the account is locked for the second step of a login and for a step-up:
20 wrong codes or recovery codes in a row were given since the last right one (A-05, ADR 0020
addendum). The code was not checked. This is only ever the answer to a request that already holds
the password (a challenge of the password step, or a session), so it says nothing to a stranger. A
right recovery code (`POST /api/v1/auth/login/second-factor` with a recovery code) unlocks it, and
so does the operator (`stuffcloud-app 2fa-reset <login>`, which switches the second factor off).
Before the lock the same wrong codes pause the app with a [too-many-requests](#too-many-requests)
answer (the detail says so; a recovery code still works).

<a id="csrf-rejected"></a>
## csrf-rejected (403)

A state-changing request (any method other than `GET`, `HEAD`, `OPTIONS`) that is not an API-token
request (no `Authorization: Bearer` header; an `Authorization` header of another scheme such as
`Basic` or `EditLink` does not count) failed the cross-site request checks of SPEC 5.5:

- the `Origin` header must be present once and equal the app address
  (`STUFFCLOUD_APP_URL`); `null`, a foreign or a malformed origin is refused;
- `Sec-Fetch-Site`, when the browser sends it, must be `same-origin`;
- the `X-CSRF-Token` header must equal the `__Host-stuffcloud-csrf` cookie, and for a logged-in
  session it must be the token bound to that session.

`detail` names the rule. Clients get the token from `GET /api/v1/auth/session` (field
`csrf_token`; the response also sets the cookie) and send it on every write; the generated client
does this when given the token, and with `refreshCsrfToken` repeats a write once with a fresh token
when the detail says the token is missing, malformed or does not match. The web app does not when the session
belongs to another account by then: the write was not meant for that one. API clients that
authenticate with a `Bearer` token in the `Authorization` header (A-08, #38) are not subject to
these checks. Every refusal is counted in `stuffcloud_auth_rejections_total{reason}`.

<a id="signup-closed"></a>
## signup-closed (403)

`POST /api/v1/auth/register` is not allowed in the instance's sign-up mode (settings group
`signup`): `invite-only` needs an `invitation`, `oidc-only` takes no local registration at all.
The `detail` says which.

<a id="not-found"></a>
## not-found (404)

No such resource or route. A settings group that was never written does not exist; its defaults
apply. `DELETE` of a missing resource is a 404 too (`apply` counts it as unchanged).

<a id="conflict"></a>
## conflict (409)

The request does not fit the current state of the resource. The second factor uses it for: an
authenticator that is active already when a new one is started (remove it first), a confirmation
when no enrolment is pending, and recovery codes when there is no second factor to recover.
A service account (`PUT /api/v1/admin/service-accounts/{login}`) whose login name a person has
gets it too: a person never becomes a service account. So does a reset link for a disabled account
(`POST /api/v1/admin/users/{login}/password-reset`): enable it first.
A zone (`PUT /api/v1/zones/{domain}`) whose site base another zone already has gets it as well.
A site gets it for an action that does not fit: a second version while there is one, a write to a version that is being
published, a publish of a version without files, a file whose name collides with another one, taking offline what is not online.
The `detail` names the state and the way out.

<a id="name-taken"></a>
## name-taken (409)

Another site has the name, the name is still held for the last owner of a deleted site (ADR 0055), or the files of the last
site of that name are not deleted yet, which takes moments. Which of them it is, is not said. Choose another name, or let the server draw one
(`POST /api/v1/sites`).

<a id="name-reserved"></a>
## name-reserved (409)

Nobody can have this name in this zone: it is on the list of the instance or of the zone, or the app or another zone lives
there. Choose another one.

<a id="hosting-not-configured"></a>
## hosting-not-configured (409)

This instance hosts no sites, because its operator has not set `STUFFCLOUD_SITES_DIR` (ADR 0057). Sites cannot be made, sent or
published. Existing ones can be seen, taken offline and deleted. `GET /api/v1/hosting` says it before anybody tries.

<a id="site-files-remain"></a>
## site-files-remain (409)

The account cannot be deleted: files of its sites are still on the server, also those of sites that are deleted already, and hosting is switched off
(`STUFFCLOUD_SITES_DIR` is not set), so nobody would delete them (ADR 0045). Nothing was changed. The operator switches hosting on again, then the
account can be deleted. What to do when the files are lost: [ACCOUNT-DATA.md](../ACCOUNT-DATA.md#while-hosting-is-switched-off).

<a id="site-passwords-not-configured"></a>
## site-passwords-not-configured (409)

This instance cannot ask for the password of a site, because its operator has not set `STUFFCLOUD_EDGE_DIR`
([docs/EDGE.md](../EDGE.md), ADR 0063). A password can be neither set nor replaced; one that a site has can be removed.
`GET /api/v1/hosting` says it before anybody tries (`site_passwords`).

<a id="read-once-not-configured"></a>
## read-once-not-configured (409)

This instance has no texts that can be read once, because its operator has not set `STUFFCLOUD_EDGE_DIR` and `STUFFCLOUD_EDGE_MARKS_DIR`
([docs/EDGE.md](../EDGE.md), ADR 0074). Send the text without `once`, or with `false`; everybody who gets the site can read it then.
`GET /api/v1/hosting` says it before anybody tries (`texts_read_once`).

<a id="last-admin"></a>
## last-admin (409)

The change of a role or a state (`PUT /api/v1/admin/users/{login}`) would leave the instance without
an admin who can log in: a person with the role `admin`, active, with a password. Service accounts and
disabled accounts do not count. Make another person an admin first, then retry.
The same answer comes when an admin is to log in through the provider only (`PUT /api/v1/admin/users/{login}/sign-in`)
while no other admin has a password: one has to stay for the day the provider is gone.

<a id="own-account"></a>
## own-account (409)

The change of a role or a state (`PUT /api/v1/admin/users/{login}`) is one of the caller's own account.
Another admin does it, or the operator on the host with `stuffcloud-app user put`. The same holds for how the account
logs in (`PUT /api/v1/admin/users/{login}/sign-in`, `stuffcloud-app user sign-in`).

<a id="content-blocked"></a>
## content-blocked (409)

The site does not go online, because one of its files is on the blocklist of the moderators (ADR 0084): the same content as in a site that was taken
down, or a name or a text that they do not allow. The answer does not say which file it is. What was online before stays as it was, and a new version
of a site with files is still there. If it is a mistake, write to the operator; the legal notice of the instance says how. A moderator removes the entry
(`DELETE /api/v1/admin/blocklist/{entry}`, `stuffcloud-app blocklist remove`), and then it can be published.

<a id="limit-reached"></a>
## limit-reached (409)

A limit of the instance is reached, for example 1000 pending invitations or 100 API tokens of
one account. Revoke or wait for some to expire, then retry. An account has at most 20 passkeys;
remove one first. Sites have the limits of the settings group `quotas`: how many an account has, the size, files and directories of
one version, and the size of everything it has. The `detail` says which one and how much is left. Versions that are not published count, and a file
that is replaced needs room for both until the new one is there. So does a version, also a smaller one: the one that is online counts until the new one is published. To make
room, drop a version that is not published or delete a site, or ask an admin for a higher limit.

<a id="archive-refused"></a>
## archive-refused (422)

A site cannot have what is in the archive, or it is no ZIP archive that this server reads (ADR 0065). The `detail` says why, and `entry` is the
path of the entry at fault, when it is one: a name that no site can have, two entries with one path, a link, an encrypted entry, a size
or a checksum that is not so, a type that is refused, or far more content than the size of the archive allows. Without `entry` it is about the archive as a whole.
`reason` has the kind of it in one word: `unreadable`, `ambiguous`, `encrypted`, `link`, `hidden-name`, `name`, `duplicate`, `type`, `too-much`, `ratio` (too many
times its own size comes out of it; the admin sets how many, settings group `archives`) or `no-index`. The
most frequent reason is that `index.html` is missing. It has to be at the top, or directly in the one folder that everything else lies in.
An archive that has other archives in it without compression can be refused because of a second end: pack those with compression.
Nothing of the archive is kept, and what is published is as it was. Try an archive with `?dry_run=true`, or on the host with
`stuffcloud-app site check-archive`.

<a id="last-login-method"></a>
## last-login-method (409)

The passkey is the only way left to log in: the account has no password and no other passkey of the
current app address (ADR 0031). Set a password first (a reset link does it, also for an account
without one) or add another passkey, then remove this one.

The link with a sign-in provider can be the last way too: always for an account that logs in through the provider only (ADR 0081).

<a id="provider-only"></a>
## provider-only (409)

An admin restricted the account to the login through the sign-in provider (ADR 0081). It gets no password, reset link, passkey or authenticator app,
whoever asks. Nothing was changed. An admin lifts it with `PUT /api/v1/admin/users/{login}/sign-in` and `{"provider_only": false}`, the operator with
`stuffcloud-app user sign-in <login> any`; after that a reset link gives the account a password.

<a id="no-linked-provider"></a>
## no-linked-provider (409)

The account cannot be restricted to the login through the sign-in provider, because it is not linked with the provider that the settings group `oidc`
names now: nobody could log in to it any more. The person logs in and links it (`/account/provider`), then try again. Without the group there is no
provider at all.

<a id="last-second-factor"></a>
## last-second-factor (409)

The authenticator app or passkey is the last second factor that works, no recovery code is left, and a passkey
that cannot be used at this address keeps the second step on (ADR 0042). Without it nobody could pass that
step. Renew the recovery codes or remove the passkey that cannot be used, then try again.

<a id="own-second-factor-missing"></a>
## own-second-factor-missing (409)

The write of the settings group `second-factor` would ask a second factor of the account that sends it, and that
account has none: it would lock itself out of everything but the set-up. Set up an authenticator app or a passkey
first. A dry run answers the same. `stuffcloud-app settings put second-factor` on the host asks nobody (ADR 0077).

<a id="passkeys-unavailable"></a>
## passkeys-unavailable (409)

The app address (`STUFFCLOUD_APP_URL`) cannot have passkeys: its host is an IP address, or it is
`http://` on a host other than `localhost`. Browsers offer WebAuthn only for a domain name in a secure
context. `GET /api/v1/features` tells beforehand (`passkeys`). The list, a rename and a removal of
passkeys that exist work all the same.

<a id="oidc-not-configured"></a>
## oidc-not-configured (409)

The instance has no single sign-on: the settings group `oidc` was never written or was deleted.
`GET /api/v1/features` tells beforehand (`oidc`). Log in another way.

<a id="provider-unavailable"></a>
## provider-unavailable (503)

The sign-in provider cannot be reached, answers with something that cannot be used, or the client secret of
the settings group `oidc` cannot be read. Nobody was refused. Other ways to log in work; the reason is in the
log of the server, for the operator ([docs/OIDC.md](../OIDC.md)).

<a id="provider-without-login-time"></a>
## provider-without-login-time (409)

Linking an account and confirming a session need a new login at the sign-in provider, and its answer does not say when
the person logged in there (`auth_time`). Nothing was changed, and nothing counts as a failed attempt. Trying again
does not help: the operator has to set the provider up ([docs/OIDC.md](../OIDC.md)). Logging in through the provider works.

<a id="mail-not-configured"></a>
## mail-not-configured (409)

The operation sends mail (`POST /api/v1/auth/password-reset/request`), but the instance has no
`smtp` settings group, or the stored password of the group cannot be opened (another secrets key, or
the server was changed in the database), so it has no mail. `GET /api/v1/features` tells beforehand (`mail`). Ask
an admin for a reset link instead (`POST /api/v1/admin/users/{login}/password-reset`, or on the
host `stuffcloud-app reset-link <login>`), or have an admin set up mail
(`PUT /api/v1/settings/smtp`, from a browser session with a fresh step-up). The answer does not depend on the account that was asked about.

<a id="secrets-not-configured"></a>
## secrets-not-configured (409)

A secret was sent as a write-only `value` (or `POST /api/v1/admin/secrets/rewrap` was called), but the
instance has no usable secrets key; nothing was stored. Use a reference (`{"ref":
"STUFFCLOUD_SECRET_..."}`), or have the operator set `STUFFCLOUD_SECRETS_KEY_FILE` (README, "Secrets
entered through the API"). `GET /api/v1/admin/secrets` tells beforehand (`writable`, `reason`).

<a id="secret-needs-reentry"></a>
## secret-needs-reentry (409)

The write keeps a stored secret (`{"stored": true}`) but changes a field that says to whom it is
presented and how, for the SMTP password `host`, `port` or `security`. The `detail` names the fields. Send the secret
again as a `value`, or use a `ref`: a stored secret is never sent to another server on its own.

<a id="stranded-sites"></a>
## stranded-sites (409)

Sites are in the way of the change, and nothing was written: a name is to be reserved that a site has, a zone is to
change or go under its sites, or a service account that has sites is to be deleted. `affected_sites` has the `total` and lists the first 100 with their address, zone,
name, visibility and the `reason`: `sub_level` (the address of the site would change), `public_sites` (it is public, and the
zone would allow none), `reserved_name`, `nested_zone` (a zone would take its address or lie below it), `zone_deleted`, `account_deleted`.
Delete those sites or make them internal first. A dry run gives the same answer.

<a id="former-app-address"></a>
## former-app-address (409)

The app was at this address until a short time ago, so its name is held for 90 days. Whoever gets the name inherits the
bookmarks and the saved passwords of the old app, and what browsers stored for it. An admin who releases it all the same confirms
that with `former_app=true`, or with `--former-app` on the host; a dry run needs it too. Nothing was changed.

<a id="method-not-allowed"></a>
## method-not-allowed (405)

The route exists but not with this method; the `Allow` header lists the methods it takes.

<a id="precondition-failed"></a>
## precondition-failed (412)

`If-Match` did not match the resource's current `ETag` (it changed since it was read, or it
does not exist), or `If-None-Match: *` was sent for a resource that exists. Read it again and
retry; the CLI exits with code 3.

<a id="precondition-required"></a>
## precondition-required (428)

`DELETE /api/v1/account` without `If-Match`, or with `*`. The path does not say which account is meant, and the session of a
browser can be another one than when its owner confirmed, so the request has to: ask with `?dry_run=true` first and send the
`etag` of that answer. Nothing was deleted.

<a id="payload-too-large"></a>
## payload-too-large (413)

The body is larger than the route takes. The detail says how many bytes that are, and [permissions.md](permissions.md) lists
the limit of every route: as much as its largest document needs, 16 KiB for most of them. `STUFFCLOUD_MAX_BODY_BYTES` can only
lower these limits. A document may also have too many values, however short it is: that is `validation-failed` with the code
`too_many`.

<a id="length-required"></a>
## length-required (411)

An upload of a file has to say its size in `Content-Length`, so that its room is found before the first byte. `curl -T <file>`
does that; `Transfer-Encoding: chunked` does not.

<a id="unsupported-media-type"></a>
## unsupported-media-type (415)

The body is not `application/json` (or another `application/*+json` type).

<a id="validation-failed"></a>
## validation-failed (422)

The document has invalid fields. `errors` lists every one of them (at most 100) with a JSON
Pointer (RFC 6901) into the request body and a stable `code`:

| code | meaning |
|---|---|
| `unknown_field` | a member the resource does not have (`meta` is ignored, not refused) |
| `missing_field` | a writable field is missing; `PUT` takes the full writable shape |
| `invalid_type` | the JSON type is wrong |
| `invalid_value` | the value breaks a rule of the field |
| `duplicate` | the value repeats an earlier list entry |
| `too_many` | the list has more entries than allowed, or the document more than 5000 values |
| `taken` | another account already has this login name or e-mail address |

API tokens (ADR 0023) answer it for the rules of a token: a scope beyond the owner's role
(`/scopes/<i>`), an admin scope without an expiry or beyond the maximum of the settings group
`tokens` (`/expires_at`, default 90 days), an expiry in the past, and a token made by an
expiring token that would outlive it. A rotation answers it too when the token no longer meets
the rules (for example after the maximum was lowered): change its expiry first.

<a id="too-many-requests"></a>
## too-many-requests (429)

Too many failed attempts: logins per client address and per login name, wrong reset tokens,
registrations per client address (SPEC 6). The attempt was not checked. The `Retry-After` header
gives the seconds until the next attempt is checked; the wait doubles with every further
failure, up to 15 minutes (registrations: one hour). It is a backoff, never a lockout.
Attempts from a session (a step-up, the confirmation of an authenticator, a password change) have a
count of their own per account, which failed logins do not raise (ADR 0027).
Starts of an authenticator enrolment count per account whether they succeed or not: six in a row pass,
then the next one waits 1 second, doubling up to 1 minute (ADR 0039).
Wrong second-factor codes have an own, persistent rule (ADR 0020 addendum): after five in a row
the authenticator app is paused for 1 minute, doubling with every further wrong code up to 6
hours, and locked at 20 ([second-factor-locked](#second-factor-locked)); the answer says that a
recovery code still works. A rolling cap that a right code does not clear stops the app after 10
wrong codes in any 24 hours: the same type, the detail "too many wrong codes in the last 24
hours", and a `Retry-After` of up to 86 400 seconds, until the oldest of them is a day old.
Attempts that are still being checked count too, so a burst of parallel requests gets no more
checks than the same requests one after another. The same type, with the detail "the server is
busy checking other passwords", answers a request that found the password-hashing queue full;
it was not checked or counted, and `Retry-After` is one second. An API token has a pace of its
own (ADR 0023): 10 requests a second on average, up to 300 at once after a quiet time; beyond it
the detail is "this API token sent too many requests" and `Retry-After` the seconds until the
next request passes. Other tokens of the same account have their own pace (while the server
remembers 50 000 of them, further ones share one). A client address that sent
more than 20 API tokens that are unknown, revoked or expired waits too, 1 second doubling up to 1
minute: the detail is "too many requests with unknown, revoked or expired API tokens from this
address". A valid token from the same address is not held back; only one made less than a second ago
may have to try again.
Hosting has limits of its own (ADR 0057): an account makes 20 sites at once, then one a minute. Its other changes of sites
have a pace too: 300 at once, then 2 a minute; and files that are sent or removed have one, together with the directories made for them: 90 000 at once, then 10 a second.
An archive is refused because of that pace only before anything of it is read (a dry run too), and is not ended by it later. What came out of archives counts, and so do the files of a text, which itself never waits for them. What edit links write does not count for the account.
So after a very large archive `Retry-After` can be some hours, for the next file and for the next archive. Taking a site offline, deleting it and dropping
a version have none. Refused requests and dry runs count
too, but no archive that is refused because of the files or because it finds no place. `Retry-After` says when the next one passes. Reading a text has a pace of its own, which counts the seconds that its answers take: 30 at once, then one in five. And no more uploads, or other requests for files (list, remove, start or publish a version), run at once than an
account or the server has places for. Then `Retry-After` is five seconds. The same holds for all requests together (ADR 0070): an account has 64 at once (signing out and withdrawing
a token or an edit link have a few more that nothing else can take), and
a request whose JSON body is not here yet can lose its place to another one when all places, or all of the account, are taken: the detail is "the server needed the place of this request for another one
before the body was here", and nothing of it was done. In all these cases the request can be sent again as it was.

<a id="unreadable-document"></a>
## unreadable-document (500)

The stored document of a settings group does not have the shape of the group: it was changed outside the app, or by another
version of it. `PUT` replaces it and `DELETE` removes it, both without `If-Match`; the `diff` of a `PUT` with `dry_run=true` shows what of it is
lost: the fields of the group, each unknown field by its name, or one entry with an empty `pointer` when the document is no JSON object and has
no fields to list. A value that may be a secret shows as `[redacted]`. The log of the server has the group and the place where the document breaks,
not what is in it, and `stuffcloud-app settings get <group>` on the host prints the stored text (not for a group that can hold a secret). While
`reserved-names` or `quotas` is in this state, nobody can create a site. While `lifetimes` is, no site gets a new end and none is deleted after its end. While `texts` is, no
text is stored and none shows pictures.

Also for a site whose row cannot be read, in the routes for admins: `DELETE /api/v1/admin/sites/{id}` removes it with its files, and nothing else works
on it (#503).

<a id="internal"></a>
## internal (500)

An internal error. The response says nothing about the cause; it is in the server log.

<a id="not-ready"></a>
## not-ready (503)

`GET /readyz`: the database is unavailable, its schema is not the one this build needs, or the web server may
serve a site that the database does not want served (ADR 0050; the detail says which).

<a id="still-served"></a>
## still-served (503)

The change is saved, but a site that it takes away, or takes off the internet, may still be served as it was: the
server could not remove the file that switches it on, or cannot read the directory of these files (ADR 0050). It
tries again every few seconds until it is done; nothing has to be sent again.

For a site with a password the same holds for the file that `edge` reads: an old password, or the access somebody got with it, may still count
(ADR 0063).

The same request once more gets this answer too, and so does every other change of a zone, change or deletion of a
site, or deletion of something that is not there, as long as any site is left open. When there was nothing to change,
the detail says so. Until it is over `GET /readyz` answers `not-ready` and the metric
`stuffcloud_site_routes_left_open` or `stuffcloud_site_routes_unchecked` is not 0. The reason is in the log. Any write
to a zone or a site can get this answer, so the operations do not list it one by one, like `internal`.

<a id="second-factor-unavailable"></a>
## second-factor-unavailable (503)

The server cannot encrypt or open the secret of an authenticator app, because its secrets key is
missing, not valid or another one (ADR 0020 addendum, #350). It is a fault of the server and says
nothing about the code: nothing was checked, and nothing was counted against the account, the
address or the challenge. From the sixth such answer in a row on, the account's next requests with a
code of the app get the same answer without another try, for the seconds in
`Retry-After` (1, doubling up to 60; ADR 0020 addendum, #373). Starts of an enrolment have the same numbers
and a count of their own (ADR 0039). For the second step of a login and a
step-up, a recovery code or a passkey works and is never held back; an enrolment that waits for its
first code keeps waiting. Only a request that already holds the password or a session gets this
answer. The operator finds the reason in the log and with
`stuffcloud-app secrets status`, and can switch a second factor off (`stuffcloud-app 2fa-reset
<login>`).

<a id="timeout"></a>
## timeout (503)

The request took longer than `STUFFCLOUD_REQUEST_TIMEOUT_SECS`, or its JSON body came too slowly: it may keep the server waiting for 10 seconds, and a second longer for
each KiB that is here (ADR 0070). Then nothing of it was done. An upload of a file of a site has a time of its own: it ends when
nothing arrives for 30 seconds, when less than 8 KiB a second arrive after the first minute, or after an hour. Nothing of the file stays; send it again, on a
slow line with fewer files at once.

<a id="storage-unavailable"></a>
## storage-unavailable (503)

The storage of the sites cannot be used at the moment: the app has just started and still looks through it, it could not be opened, it is full, or it failed (ADR 0057). Uploads and new
versions get it too when less than `STUFFCLOUD_SITES_RESERVE_MB` would stay free on its disk; publishing and deleting go on. The
operator finds the reason in the log. The app tries to open it again every minute. A publish that failed this way is repeated by the app; `GET` of the site says when it is
online. Sites can still be taken offline and deleted.
