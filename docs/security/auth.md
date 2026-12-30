# Authentication: threat model and ASVS check

Issue: [#43](https://github.com/Mozra-the-great/stuffcloud/issues/43) (A-13), state of 2026-12-27.
Basis: [SPEC 6](../SPEC.md#6-users-roles-and-authentication); ADR [0005](../adr/0005-auth-model.md),
[0020](../adr/0020-second-factor-and-step-up.md), [0023](../adr/0023-api-tokens.md), [0031](../adr/0031-passkeys.md),
[0043](../adr/0043-oidc-login.md), [0077](../adr/0077-a-second-factor-that-the-instance-asks-for.md).

This document says what threatens the login and the accounts, what the code does about it, and what is left. The rules themselves are
in the SPEC and the ADRs. It was written by reading the code, function by function, and by the tests named in the ADRs; nobody
from outside has tested the running app. Hosted sites have a [threat model of their own](hosting.md).
Short on time? Read sections 4 (open) and 5 (accepted).

The review found **nothing critical or high**. Paths below are relative to `crates/`.

## 1. What is protected, from whom

| Asset | Why it matters |
|---|---|
| Accounts and sessions, an admin's above all | Full control of the instance |
| Password hashes, TOTP secrets, passkeys, hashes of tokens and links | Ways in, or what is left of them in a copy of the database |
| Secrets of the operator (mail, provider), the secrets key | Ways into other services |
| Who has an account here | Personal data, and the start of every attack on a password |
| The audit log | The only answer to "who did this" |

| Actor | Can do | Trust |
|---|---|---|
| Client on the LAN, not logged in | Any request to the app address | None |
| Hosted site on the same domain | Runs scripts in the browser of a visitor, may plant cookies for the parent domain | None |
| Account holder | Own account; may be stolen or hostile | Low |
| API token, service account | What its scopes and the role of its owner both allow | As its owner, at most |
| Admin | Accounts, settings, zones | High |
| OpenID provider | Says who somebody is, and which role they get | High, for linked accounts and mapped roles |
| Operator, shell on the host | Everything | Full |

The app address is not reachable from the internet through the tunnel ([hosting.md](hosting.md), B5).

## 2. The ways in

This is the complete list. Every way starts a session with new random tokens; the sessions do not differ afterwards.

| Way | Proves | Asks for a second factor | Can be used as a step-up |
|---|---|---|---|
| Password (`app/src/accounts.rs`, `login`) | Password | Yes, when the account has one | Yes, with the code or a passkey |
| Second step (`app/src/second_factor.rs`, `app/src/passkey_api.rs`) | Password and code, recovery code or passkey | It is one | |
| Passkey alone (`app/src/passkey_api.rs`, `login_passkey`) | Device and its unlocking; user verification is required | No, it is two factors | Yes |
| Provider (`app/src/oidc_api.rs`, `login_oidc`) | What the provider demands | **No**, see section 5 | Yes, after a new login there |
| Registration (`register`) | Open sign-up or an invitation | New account, role `user` | |
| API token (`app/src/auth.rs`, `authenticate`) | 256 random bits | No; made by a session with a step-up, by a token within its own rights, on the host, or once from the bootstrap file | Never |

An instance can demand a second factor (settings group `second-factor`, ADR 0077). An account whose password alone logs in then gets a session
that sets a factor up, logs out or deletes the account, and nothing else. It has `deadline_days` for that (ADR 0080). Afterwards the right password
starts no session at all, and a session from before can only log out, until an admin gives new time. The answer that says so comes only after the right password.

An admin can restrict an account to the provider (ADR 0081). Then every row above but the provider and the API tokens is closed: what the account had is removed, and triggers of the
database refuse to store it again (`db/migrations/0038_provider_only.sql`), so no way in has to ask. The account can be used for `access_days` after its last login there
(`core/src/provider_only.rs`, `is_over`), asked with every request and in every write. Then its sessions are over and its API tokens wait.

A reset link sets a new password and starts no session. On the host, `reset-link`, `2fa-reset` and the other commands need the
database file and nothing else.

## 3. Threats (STRIDE)

S spoofing, T tampering, R repudiation, I information disclosure, D denial of service, E elevation of privilege.

| Part | Threats | Measure | What remains |
|---|---|---|---|
| Password login | S guessing, lists of stolen passwords; I who has an account; D work of the hashing, locking somebody out; R | Waits per client and per account, places taken before the check (`app/src/throttle.rs`, `CLIENT_RULE`, `ACCOUNT_RULE`, `Reservation`); Argon2id with a dummy hash and a bounded queue (`app/src/password.rs`, `Passwords::verify`); one answer for unknown, disabled and service accounts (`refuse_login`); the hash is compared again in the transaction (`complete_password_login`), and a right password that waits for a second factor leaves `login.second_step_started` | Passwords from a leak that are not easy to guess, without a list of the operator (ADR 0076) |
| Sessions, cookies | S theft, fixation; E rights of yesterday | 256-bit tokens, stored as hashes; `__Host-`, `HttpOnly`, `Secure` (`app/src/auth.rs`, `SESSION_COOKIE`); new tokens at login and step-up; idle and absolute timeout, a session from the future is over (`Timeouts::evaluate`, `purge_expired`); checked again in every write (`db/src/caller.rs`, `begin`); the owner sees the sessions and ends one with a step-up (`app/src/session_list.rs`) | Whoever copied the cookie is no entry of their own in the list, and "sign out everywhere" ends that session too (ADR 0075) |
| CSRF | S request of another site, planted cookie | `Origin`, `Sec-Fetch-Site` and a token bound to the session (`core/src/csrf.rs`, `check`); a cookie sent twice counts as none (`core/src/cookie.rs`, `lookup`) | A planted cookie can log somebody out (ADR 0005) |
| Registration, invitations | E a role; I taken names; D many accounts | Always the role `user`; invitations are hashed, single use, limited in number and time (`register`, `create_invitation`); waits per address (`REGISTER_RULE`) | Taken names are visible with open sign-up; the address is not verified |
| Password reset | S stolen link; I who has an account; E an admin's account | Hashed, once, 60 minutes, ends sessions and tokens (`redeem_password_reset`); always `202` (`request_password_reset`); admins and former admins only from the host; the second factor stays; the secret is in the fragment and leaves the address first (`web/apps/web/src/account/fragment.ts`) | Passkeys and links to a provider stay; the page says so |
| Second factor | S guessing, using a code again; D locking the app; I copy of the database | Last step remembered, pause, daily cap and lock in one transaction (`db/src/second_factor.rs`, `complete_second_step`); recovery codes work once; TOTP secrets encrypted with the secrets key (`db/src/totp_secrets.rs`, `store`) | Plain text without a key, with a warning at every start; see section 5. Off by default as a demand: `second-factor` asks admins or everybody (`db/src/required_factors.rs`, `core/src/policy.rs`, `admit`), read with every request and in every write |
| Step-up | E unlocked browser, stolen session | Password and factor, or a passkey, in the last 5 minutes, new tokens, wrong tries counted (`Database::step_up`); demanded per route (`app/src/server.rs`, `table`) | In the 5 minutes after a login an open browser can do everything |
| Passkeys | S phishing, replay, copied key | Exact origin, relying party and user verification (`passkey/src/lib.rs`, `verify`); a challenge is answered once and for its purpose only (`app/src/open_table.rs`, `take`); the counter is compared in the transaction (`complete_passkey_login`) | The copy of a synced passkey is not noticed |
| Provider | S mixed-up or injected answer, false token; E groups | State, nonce, PKCE and a cookie of the browser (`app/src/oidc_api.rs`, `login_inner`); signature, issuer, audience, times (`oidc/src/token.rs`, `verify`); a person is issuer and subject, never an address; the last admin stays (`settle_role`) | A hostile provider can enter every linked account and give each mapped role; who leaves there [stays here](../OIDC.md#when-somebody-leaves), for `access_days` when the account is restricted to the provider (ADR 0081), without limit when it is not |
| API tokens, service accounts | S leak; E more rights | Hashed; rights are scopes cut to the role; a new token has no more than its maker (`core/src/api_token.rs`, `check_grant`), checked again in the transaction (`put_token`); revoking goes down the tree; admin scopes need an end | A token without an end works until it is revoked. Those of an account without the factor it needs wait (ADR 0077), and those of one that is restricted to the provider and has not been there for `access_days` (ADR 0081) |
| Edit links of texts | S a link that leaks; E more than the text; I a guess at what exists; D the places of others | Hashed, one for each text, replaced and withdrawn at once, except for a change that is being published at that moment; two requests that name no site (`app/src/access.rs`, `EditLink`), checked again in the transaction (`db/src/edit_links.rs`); it ends when the text becomes files, and a page or script that came through it needs a yes of the owner then (`app/src/site_conversions.rs`, `agreed`); one answer for every link that opens nothing; the CSRF check stays; pace and places apart from those of accounts (`app/src/hosting.rs`, `admit_link_write`); the secret is in the fragment and in `Authorization` | Who has the link can empty the text, and nobody can be told apart (ADR 0069) |
| Authorisation | E a forgotten check | Every route has a requirement, compared with the OpenAPI document at the start (`app/src/access.rs`, `verify`); one matrix (`core/src/policy.rs`, `decide`); a test asks every route as every caller | |
| Secrets at rest | I backup; T a swapped value | XChaCha20-Poly1305, bound to place, fields and key (`core/src/keyring.rs`, `associated_data`); files for the owner only (`db/src/files.rs`) | Who has database and key has all; who can write the database can write a password hash |
| Account administration | E promoting oneself; D no admin left; R | Step-up; never the own account, never the last usable admin (`db/src/admin_accounts.rs`, `put_person`); disabling ends every way in at once (`close`), and all sessions of a person can end without it (`db/src/sessions.rs`, `sign_out_person`); audited | An admin does not see the single sessions of somebody else, on purpose (ADR 0075) |
| Bootstrap, host commands | S default password; I secrets in output | Only into an empty database, no default password, no secret values in the file (`app/src/bootstrap.rs`); the rules of the API | The shell is full control; reset links appear in the terminal |
| Audit log | R missing rows | Written in the transaction of what they describe; no route changes or deletes one; a gap is named in the log | See section 5 |

**The clock** is part of every lifetime. What was made while it ran ahead is over once it is right again, with a tolerance of 60 seconds
(`core/src/session.rs`, `starts_ahead`): sessions, invitations, reset links, sign-in challenges, open set-ups of an authenticator app. API
tokens end at the time somebody chose, so they are not affected. A login at the provider from the future counts as none
and is forgotten for good (`db/src/provider_only.rs`, `forget_future_logins`), so it does not count when its time comes either (ADR 0081). Keep the host in sync.

## 4. Open

Nothing at the moment.

## 5. Accepted

| What | Why |
|---|---|
| A login through the provider asks for no second factor here, and `acr` and `amr` are not read | Decided by the owner (ADR 0043, decision 15): the provider demands it, and providers name their methods differently. It also holds for somebody who turns on a second factor here later. A demand of the instance (ADR 0077) leaves accounts without a password here alone for that reason; one that has a password too needs a factor, however it logs in. An admin who restricts an account to the provider takes it out of the demand, and the answer says so (ADR 0081) |
| Who knows only the password of an account without a second factor can set one up, or delete the account, also where one is demanded | The password is the whole proof such an account has. Every change of a factor ends the other sessions and is mailed to the owner (ADR 0040), and the host can undo it. The answer to a write of the setting says how many such accounts are left (ADR 0077). Where a factor is demanded this ends with the deadline (ADR 0080), except for admins while no other usable admin is in time: an instance that nobody can manage would be worse. When the time of all admins is over, whoever knows the password of one can set up a factor there, and that locks the other admins whose time is over; the way back is the host (`2fa-reset`, `reset-link`, `user release`) |
| The role that a provider gave lasts until the next login through it, for a passkey, a password and a token too | The app hears nothing from the provider between logins. The guide says [what to do](../OIDC.md#when-somebody-leaves); a test fixes the behaviour. An account that is restricted to the provider keeps it for `access_days` at most (ADR 0081) |
| Recovery codes have 80 random bits and are stored as a salted SHA-256, not with a password hash | 2^80 tries per code are out of reach (ADR 0020, addendum of 2026-12-25) |
| The address of a registration is not verified | Nobody is ever logged in or linked by an address, and a reset link goes only to the address stored. Somebody can take a foreign address: its owner cannot register with it then, and gets an account without an address through the provider, until an admin deletes the other account |
| A clock far ahead makes the audit log look old, and the purge deletes all but its newest row | Documented in [ADR 0035](../adr/0035-audit-log.md). The database cannot tell a wrong clock from a long time without use: the purge of the sessions writes rows with the wrong time first, and an instance that was off for a year must still delete what is too old |
| An invitation needs no step-up and can be made with an API token | ADR 0026: it gives the role `user` and nothing else, and goes when its token is revoked |
| Who knows the password can lock the authenticator app with 20 wrong codes | Otherwise the codes could be guessed. Recovery codes and passkeys still work, and the owner gets a mail when mail is set up (ADR 0020) |
| Starting a login with a passkey or through the provider has no wait | It checks no secret. Each address has 64 places. When all 4096 are taken, whoever has most open loses the oldest, so it takes about as many addresses as places to push out a stranger; the login with a password is not affected (ADR 0031, addendum of 2026-12-25) |
| `/metrics` needs no login | It has counts, no names. The shipped Caddy configuration forwards only `/api/*`; do not publish the port of the app |

## 6. OWASP ASVS 5.0.0, level 2

Compared with the [published text of version 5.0.0](https://github.com/OWASP/ASVS/tree/v5.0.0/5.0/en) (chapters V6 to V10, the requirements of level 1 and 2). "Not applicable" means that the app
does not have the thing.

### V6 Authentication

| Requirement | Result | Where, or why not |
|---|---|---|
| 6.1.1 Rate limits documented, no malicious lockout | Met | SPEC 6 and ADR 0005: waits, never a lockout by strangers. The numbers are fixed in `app/src/throttle.rs` |
| 6.1.2 Context-specific words documented | Met | Login name and address, the name of the software and the address of the instance (SPEC 6, ADR 0076) |
| 6.1.3 All ways in documented with their strength | Met | Section 2 |
| 6.2.1 At least 8 characters | Met | 12 by default, never below 8 (`core/src/account.rs`) |
| 6.2.2, 6.2.3 Change with the current password | Met | `change_password` |
| 6.2.4 Not among the 3000 most common | Partly | Rules of our own instead of a list (`core/src/easy_password.rs`, ADR 0076): of the passwords with 12 characters or more on two public lists 372 of 1,212 and 188 of 488 are refused, and 1,614 of 7,661 on a German one that was not used to choose the words; of the first 3,000 with 8 or more 1,735, 1,881 and 1,608. All of them with a list of the operator |
| 6.2.5 No rules for kinds of characters | Met | Only length, the own name or address, one repeated character, and what is easy to guess (ADR 0076) |
| 6.2.6, 6.2.7 Masked, paste and password managers work | Met | `type="password"` and `autocomplete` in `web/apps/web/src/account`; nothing listens to a paste |
| 6.2.8 Checked exactly as received | Deviation | Unicode is normalised (NFKC), as NIST SP 800-63B advises, so that a password works on every keyboard. Nothing is cut or changed in case |
| 6.2.9 At least 64 characters allowed | Met | 256 |
| 6.2.10 No forced change | Met | |
| 6.2.11 Context-specific words refused | Met | `easy_to_guess` with the names of 6.1.2, alone or with a common word and a few more characters |
| 6.2.12 Checked against breached passwords | **Not met by default** | `STUFFCLOUD_PASSWORD_BLOCKLIST_FILE`; without it only what is easy to guess is refused. ADR 0076 has the ways to include a list |
| 6.3.1 Measures against guessing as documented | Met | `app/src/throttle.rs` |
| 6.3.2 No default accounts | Met | `app/src/bootstrap.rs` |
| 6.3.3 Second factor required | Met when set | `required_for` of the settings group `second-factor`; off by default, a decision of the owner (ADR 0077); locked after `deadline_days` (ADR 0080) |
| 6.3.4 No undocumented way in, same strength everywhere | Partly | The provider's login asks for no factor here, also when the instance demands one, section 5 |
| 6.4.1 Initial secrets random and short-lived | Met | Invitations and reset links |
| 6.4.2 No secret questions | Met | |
| 6.4.3 Reset does not go around the second factor | Met | `redeem_password_reset` starts no session and leaves the factor |
| 6.4.4 Identity checked when a factor is lost | Partly | `2fa-reset` on the host; who asks for it is for the operator to check |
| 6.5.1 Codes work once | Met | `core/src/totp.rs`, `verify`; `db/src/second_factor.rs` |
| 6.5.2 Codes below 112 bits with a password hash | **Deviation** | 80 bits with SHA-256 and a salt of 128 bits, section 5 |
| 6.5.3, 6.5.4 From a secure generator, 20 bits or more | Met | Random numbers of the operating system |
| 6.5.5 A TOTP code lives 30 seconds at most | Deviation | One step before and after is accepted for phones with a wrong clock (RFC 6238), and none twice |
| 6.6.1 to 6.6.3 Codes by phone or another channel | Not applicable | Not offered; a reset link logs nobody in |
| 6.8.1 No mix-up between providers | Met | Issuer and subject are stored together |
| 6.8.2 Signatures always checked | Met | `oidc/src/token.rs`, `verify` |
| 6.8.3 SAML | Not applicable | |
| 6.8.4 Strength and time of the provider's login | Partly | `auth_time` for a link and a step-up; `acr` and `amr` are not read, also where a second factor is demanded: ADR 0077, decision 8, and section 5 |

### V7 Session management

| Requirement | Result | Where, or why not |
|---|---|---|
| 7.1.1 Timeouts documented and justified | Met | 8 hours without use, 7 days at most, both configurable (SPEC 6). That is longer than NIST SP 800-63B recommends for two factors (a day at most). The reason: what could take over an account or the instance needs a proof from the last 5 minutes, whatever the age of the session. An operator who wants the shorter time sets it |
| 7.1.2 Parallel sessions documented | Met | 10 by default, then the oldest ends |
| 7.1.3 Sessions with a provider documented | Met | [OIDC.md](../OIDC.md#when-somebody-leaves), ADR 0043 |
| 7.2.1 to 7.2.3 Checked by the server, made for the session, 128 bits | Met | 256 bits (`core/src/token.rs`) |
| 7.2.4 New token at login and re-authentication | Met | `insert_session`, `Database::step_up` |
| 7.3.1, 7.3.2 Idle and absolute timeout | Met | `Timeouts::evaluate` |
| 7.4.1 An ended session is over | Met | The row is deleted, and every write looks again |
| 7.4.2 Disabling and deleting end all sessions | Met | `close` in `db/src/admin_accounts.rs` |
| 7.4.3 Other sessions end after a change of a factor | Met | Always, without asking (`end_other_sessions`, `change_password`, `redeem_password_reset`) |
| 7.4.4 Log out visible on every page | Not met as worded | The button is on the account page, which every page links to |
| 7.4.5 Admins end the sessions of one or all | Partly | All of one person: `DELETE /api/v1/admin/users/{login}/sessions`, or `session end-all` on the host (ADR 0075). Nothing ends those of all accounts at once |
| 7.5.1 New proof before sensitive changes | Met | Step-up routes, see [permissions.md](../api/permissions.md). The address cannot be changed |
| 7.5.2 See and end one's own sessions | Met | `/account/sessions`; ending a single one needs a step-up (ADR 0075) |
| 7.6.1 Lifetimes between app and provider as documented | Met | Each has its own; a log out there does not reach the app (ADR 0043) |
| 7.6.2 No session without an action | Met | An answer this tab did not ask for is sent only after a click (ADR 0054) |

### V8 Authorization

| Requirement | Result | Where, or why not |
|---|---|---|
| 8.1.1, 8.1.2 Rules for functions, data and fields documented | Met | [permissions.md](../api/permissions.md) (generated), SPEC 6 and 10.4 |
| 8.2.1 Functions | Met | `app/src/access.rs`, `core/src/policy.rs` |
| 8.2.2 Data of others | Met | Queries of the account area take the account from the session, not from the request |
| 8.2.3 Fields | Met | Unknown fields are refused, and a role is never a field of what the owner writes |
| 8.3.1 Enforced on the server | Met | `app/src/access.rs` |
| 8.4.1 Tenants | Not applicable | One instance is one tenant; sites are the matter of [hosting.md](hosting.md) |

### V9 Self-contained tokens

Only the ID token of the provider is one. Sessions and API tokens are random references.

| Requirement | Result | Where, or why not |
|---|---|---|
| 9.1.1 Signature checked first | Met | `signed_claims` |
| 9.1.2 Allowed algorithms | Met | RS256 and ES256, nothing else (`oidc/src/keys.rs`) |
| 9.1.3 Keys from a known source | Met | Only from the origin of the issuer; addresses and keys in the header of a token are not read |
| 9.2.1 Validity | Met | `exp`, `iat`, `nbf`, with 60 seconds of tolerance |
| 9.2.2 Right kind of token | Met | `typ` must be `JWT` or missing, and the nonce has to be ours |
| 9.2.3 Audience | Met | Our client and no other |
| 9.2.4 Audience set by the issuer | Not applicable | The app issues no such token |

### V10 OAuth and OIDC

The app is a client only: 10.3 (resource server), 10.4 (authorization server), 10.6 (provider) and 10.7 (consent) are not applicable.

| Requirement | Result | Where, or why not |
|---|---|---|
| 10.1.1 Tokens only where they are needed | Met | The browser never gets one of the provider |
| 10.1.2 Answers belong to this transaction and browser | Met | State, nonce, PKCE and a cookie (`login_inner`) |
| 10.2.1 CSRF of the code flow | Met | PKCE and state |
| 10.2.2 Mix-up of servers | Met | One provider at a time, and `iss` is checked in the answer when it is there and in the token |
| 10.5.1 to 10.5.4 Nonce, `sub`, issuer of the metadata, `aud` | Met | `oidc/src/token.rs`, `oidc/src/provider.rs` |
| 10.5.5 Back-channel logout | Not applicable | Not built (ADR 0043) |
