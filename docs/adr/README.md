# Architecture decision records

An architecture decision record (ADR) writes down a decision that is expensive to reverse:
the context it was taken in, what was decided, what follows from it and which alternatives
were considered. The ADRs do not replace [`docs/SPEC.md`](../SPEC.md); the SPEC says *what*
stuffcloud is, an ADR says *why* a core choice was made and what it costs.

## Index

| ADR | Title | Status | Date |
|---|---|---|---|
| [0001](0001-stack.md) | Stack: Rust backend, Svelte/Vite SPA frontend | Accepted (SQLite driver: rusqlite, addendum 2026-11-19; `synchronous = FULL`, addendum 2026-12-24) | 2026-11-14 |
| [0002](0002-static-hosting-and-origin-isolation.md) | Static-only hosting and origin isolation | Partly superseded by ADR 0009 (sessions and CSRF: addendum 2026-11-19) | 2026-11-05 |
| [0003](0003-storage-abstraction.md) | Storage abstraction with a filesystem default | Accepted (the trait, the layout: ADR 0048) | 2026-11-05 |
| [0004](0004-client-side-tools.md) | Client-side-first tool execution and asset loading | Accepted | 2026-11-05 |
| [0005](0005-auth-model.md) | Auth model: local accounts, passkeys, TOTP and OIDC | Partly superseded by ADR 0009 and ADR 0036 (the actor of a refused API token) (sessions and CSRF, authorisation, local accounts, A-03 hardening: addenda 2026-11-19; which answers clear the session cookie, login and accounts after the ultrareview: addenda 2026-12-19; a credential has to hold when its write runs: addendum 2026-12-22; and a token what it was let in with, the session cap after a clock change, a lookup that never waits for a lock, where a refused write is recorded, uses from the future, an audit row that could not be written, a gap in the audit log: addenda 2026-12-23; the WebAuthn library: ADR 0031; what begins in the future is over, the trace of a right password: addendum 2026-12-25) | 2026-11-05 |
| [0006](0006-edge-and-core.md) | Public surface: the minimal `edge` process and the shared `core` crate | Accepted (the database of `edge`: ADR 0060) | 2026-11-14 |
| [0007](0007-test-strategy.md) | Test strategy: err on the side of too many tests | Accepted (Python CI helpers and the TypeScript logic of web/ under the mutation rule: addenda 2026-11-26) | 2026-11-14 |
| [0008](0008-pixel-art-animation-runtime.md) | Pixel-art animation runtime: CSS transform keyframes with `steps()` | Accepted | 2026-11-16 |
| [0009](0009-zone-model-and-shared-domain-isolation.md) | Zone model: per-site visibility, per-zone policy, app on a shared domain | Accepted (visibility of anonymous and signed-in sites: addendum 2026-11-19) | 2026-11-16 |
| [0010](0010-api-first-and-configuration-as-code.md) | API-first and configuration as code | Partly superseded by ADR 0043 (the OIDC group mapping) (write-only secrets: addendum 2026-11-19, how they are built, bound to their server, entering one again and changed rows, the mark "managed as code": 2026-12-23, the memory of a body: 2026-12-25) | 2026-11-16 |
| [0011](0011-spa-routing-and-i18n.md) | SPA routing, focus management and internationalisation | Accepted (the tools' own texts load with the tool: addendum 2026-12-09) | 2026-11-19 |
| [0012](0012-tool-registry-and-worker-pool.md) | Tool registry, manifest schema and worker pool | Partly superseded by ADR 0038 (decision 7, the admin toggle replaces the file) (a tool's own texts: addendum 2026-12-09) | 2026-11-19 |
| [0013](0013-pdf-tools.md) | PDF tools: engines, workers, what a new file keeps, limits | Accepted | 2026-11-19 |
| [0014](0014-frontend-components-from-shared-design-kit.md) | Frontend components from the shared design kit kern | Partly superseded by ADR 0016 (decision 4, the design source, and the generated `tokens.css` of decision 3) | 2026-11-26 |
| [0015](0015-optional-mailer.md) | The optional mailer: the `smtp` settings group, TLS, an in-memory queue, reset by e-mail | Partly superseded by ADR 0026 (decision 1 in part, who writes the `smtp` group; the "no escalation" reasoning) and ADR 0042 (decision 4, the places of the mails). The `ring` provider stays, post-quantum as a residual risk: addendum 2026-12-09 | 2026-11-26 |
| [0016](0016-kern-is-the-design-source.md) | kern is the design source; `docs/design` is a frozen reference | Accepted | 2026-11-26 |
| [0017](0017-offline-service-worker.md) | Offline service worker at `/sw.js`, covered by the privacy check | Accepted | 2026-11-27 |
| [0018](0018-pdf-password-and-metadata.md) | PDF passwords and metadata: qpdf as WebAssembly, pdf-lib for metadata | Accepted (decision 6, removing a password lifts the restrictions too: addendum 2026-12-08; the CSP the password tool needs: addendum 2026-12-23) | 2026-12-04 |
| [0019](0019-image-editing.md) | Image editing: the browser decodes and saves, own code changes the pixels | Accepted | 2026-12-09 |
| [0020](0020-second-factor-and-step-up.md) | Second factor: TOTP, recovery codes and step-up re-authentication | Partly superseded by ADR 0025 (decision 10, the reset link without step-up) and ADR 0027 (decision 9, the count of a step-up) and ADR 0039 (the limit on starts of an enrolment); one transaction for code and session: addendum 2026-12-22; the later of cap and pause, proofs and wrong codes from the future: addenda 2026-12-23; encrypted TOTP secrets (completes decision 4), attempts without a usable key and plain rows next to one: addenda 2026-12-23; the reason for the hashes of recovery codes, set-ups from the future: addendum 2026-12-25 | 2026-12-09 |
| [0021](0021-image-convert-compress.md) | Image convert and compress: browser codecs first, AVIF and oxipng as WebAssembly, metadata removed by construction | Partly superseded by ADR 0029 (decision 7, no switch to keep metadata; the default stays) | 2026-12-10 |
| [0022](0022-pdf-compress.md) | PDF compression: pictures shrunk and saved again in the browser, pdf-lib packing; qpdf and Ghostscript measured, not shipped | Accepted (more kinds of pictures, colour profiles, grey with a profile: addenda 2026-12-23) | 2026-12-10 |
| [0023](0023-api-tokens.md) | API tokens and service accounts: hashed `sct_` secrets without a cache, one grant rule, step-up for sessions, a bootstrap token from a file | Partly superseded by ADR 0036 (the actor of a refusal) and ADR 0046 (the role of a service account needs a step-up) (provenance and cascading revocation; guesses, limits and the bootstrap file; bounded rows and the example secret, the command line before the first start, a 404 without side effects, the trace of refused token requests, 2026-12-23: addenda) | 2026-12-10 |
| [0024](0024-background-removal-and-pixel-art.md) | Background removal and pixel-art filter: U²-Netp on ONNX Runtime Web (one thread), fetched on first use from our own origin; BiRefNet-lite measured, not shipped | Accepted | 2026-12-10 |
| [0025](0025-step-up-for-admin-reset-links.md) | Step-up for admin reset links: a session that just proved the password, never an API token | Partly superseded by ADR 0035 (the row of an invitation is purged by age) and ADR 0037 (own tokens of a demoted person) (a token reaches only its own subtree, the issuer as it is now, invitations by token: addendum 2026-12-19; the owner's role as it is now, a lower role narrows the tree, invitations go with their token: addendum 2026-12-19, #320) | 2026-12-10 |
| [0026](0026-step-up-for-mail-and-sign-up-settings.md) | Step-up for the mail and sign-up settings: writing the `smtp` and `signup` groups needs a session that just proved the password, never an API token | Accepted | 2026-12-19 |
| [0027](0027-throttle-count-of-a-session.md) | Attempts from a session (step-up, authenticator confirmation, password change) have a throttle count of their own, which strangers cannot raise | Accepted (two budgets, the end of all sessions, requests held open across it, and a hang-up before the check: addenda 2026-12-23) | 2026-12-22 |
| [0028](0028-session-in-the-browser.md) | The session in the browser: read on the account pages only, one store that drops late answers, a narrow exemption of the privacy check for account pages | Accepted; another account in another tab: addendum 2026-12-24 | 2026-12-23 |
| [0029](0029-keep-author-and-copyright.md) | The image converter keeps author and copyright notice when asked, in a block of its own, and no colour profile | Accepted | 2026-12-23 |
| [0030](0030-link-secrets-and-password-pages.md) | Secrets of links leave the address before the page draws, what is offered comes from the API, the password page confirms the session itself | Accepted | 2026-12-23 |
| [0031](0031-passkeys.md) | Passkeys: `passkey-auth` behind one crate, user verification always, a passkey is a whole login and a whole step-up, the last way to log in stays | Partly superseded by ADR 0034 (the library, the algorithms) and ADR 0039 and 0041 (what is audited about refusals and the counter) (the limit of ceremonies per account, an exhausted counter, the texts of the reset: addendum 2026-12-23; whose ceremony makes way: addendum 2026-12-25) | 2026-12-23 |
| [0032](0032-account-sites-load-anywhere-send-home.md) | Account sites load from anywhere and send only to themselves; no service workers on sites | Accepted | 2026-12-23 |
| [0033](0033-account-administration.md) | Account administration: role and state as one resource, the last usable admin stays, disabling ends every way in | Partly superseded by ADR 0037 (decision 7, what ends with a role change) | 2026-12-23 |
| [0034](0034-passkey-library.md) | The passkey library: `webauthn-rs-core` with a strict reader of our own, ES256 and RS256; `md5` and `sha1` only below it, unused | Accepted (a stored key we cannot check is not usable: addendum 2026-12-23) | 2026-12-23 |
| [0035](0035-audit-log.md) | The audit log can be read by an admin with a permission of its own, and only its age removes a row; the retention is deployment configuration | Partly superseded by ADR 0039 (the row of a counter) | 2026-12-23 |
| [0036](0036-refusals-name-the-token.md) | The audit row of a refusal names the API token | Accepted (a second token may never be named: addendum 2026-12-23) | 2026-12-23 |
| [0037](0037-former-admins.md) | An account that was an admin gets reset links only from the host; its tokens beyond the role and its invitations end with the role | Accepted (which service accounts an answer names: addendum 2026-12-23; the tokens that wake up: addendum 2026-12-24) | 2026-12-23 |
| [0038](0038-tool-switches.md) | Tools are switched off by a settings group that can only take tools away; host command for all settings groups | Accepted | 2026-12-23 |
| [0039](0039-attempts-of-a-session.md) | What refused attempts of a session leave in the audit log, and a limit for starts of an authenticator enrolment | Partly superseded by ADR 0041 (the second step of a login, the counter per passkey) (how many accounts fill the table: addendum 2026-12-23) | 2026-12-23 |
| [0040](0040-notices-of-sign-in-changes.md) | The owner of an account is told by mail and on the account page when a way to log in changes; limits per kind of change | Partly superseded by ADR 0042 (decision 1, API tokens are told too; decisions 7 and 8, the delivery) | 2026-12-23 |
| [0041](0041-second-step-with-a-wrong-passkey.md) | A wrong passkey after the right password has an audit row that nothing holds back, and the fifth ends the password step | Accepted | 2026-12-23 |
| [0042](0042-notices-of-tokens-and-their-delivery.md) | New and widened API tokens are told too; notices wait in the database and nobody else can delay them; a passkey is renamed only with a step-up; the last usable second factor stays | Partly superseded by ADR 0046 (the kinds for service accounts, a token that wakes others, when a notice is marked) | 2026-12-23 |
| [0043](0043-oidc-login.md) | Login through an OpenID provider | Accepted; partly superseded by ADR 0054 (what linking asks of the provider); who is locked at the provider stays here: addendum 2026-12-25 | 2026-12-23 |
| [0044](0044-privacy-and-legal-pages.md) | The privacy page is part of the app and compared with the code by tests; imprint, abuse contact and additions are the settings group `legal`, plain text | Accepted | 2026-12-24 |
| [0045](0045-export-and-deletion-of-an-account.md) | A copy of an account as one JSON document, and its deletion: one list of every column, audit rows stay with a number that leads to nobody, the login name is free at once | Accepted; the cost of the clean-up of the file, invitations for the address, which account is deleted: addenda 2026-12-24; no account goes whose files nobody would delete: addendum 2026-12-25 | 2026-12-24 |
| [0046](0046-waking-tokens-is-widening-them.md) | Waking the tokens of a service account counts as widening them: its role needs a step-up from a session, and the person behind it is told; tokens of service accounts have notices of their own | Accepted | 2026-12-24 |
| [0047](0047-zones-and-names-of-sites.md) | Zones and the names of sites: a table with a unique site base, writes that would strand sites are refused with their list, a chosen name is held for 90 days | Partly superseded by ADR 0052 (decision 10 for service accounts, the release of a former address of the app), ADR 0053 (one limit for every account) and ADR 0055 (which names are held and count, the clock of a former address) (former addresses of the app, limit per account, releasing a held name: addendum 2026-12-24) | 2026-12-24 |
| [0048](0048-filesystem-storage.md) | How sites lie on the disk, and how one is replaced | Accepted (a discard after a failed publish, how to look for leftovers, something foreign in the place of a site: addenda 2026-12-24; free room, pages and the id of the store: addendum 2026-12-25) | 2026-12-24 |
| [0049](0049-how-caddy-learns-which-sites-exist.md) | One generated Caddy configuration for every instance; one empty file per site says that it is served, to whom and how, read at every request; plain HTTP from the tunnel connector | Partly superseded by ADR 0050 (decision 6, the order of the steps) and ADR 0051 (decision 8, plain HTTP from the tunnel connector); the steps of a publish and its states: addenda 2026-12-24 | 2026-12-24 |
| [0050](0050-routes-follow-the-database.md) | The routes of the sites follow the database: commit first, then the files, then the answer; one pass that compares everything, closing before opening; a site that stays is a 503 and an instance that is not ready | Accepted (without the lock files only go: addendum) | 2026-12-24 |
| [0051](0051-tls-to-the-tunnel-listener.md) | TLS from the tunnel connector to Caddy: the listener speaks nothing else, the certificate comes from an authority of Caddy's own under a fixed `.internal` name, the connector gets its root as one file and always verifies | Accepted | 2026-12-24 |
| [0052](0052-what-stays-of-a-service-account-and-of-a-former-app-address.md) | A service account with sites is not deleted; an admin can release a former address of the app before its time, after a confirmation of its own | Accepted | 2026-12-24 |
| [0053](0053-limits-of-one-account.md) | An admin can give one account a limit of its own for sites, more or less than the instance says; it deletes nothing | Accepted; the other limits: ADR 0061 | 2026-12-24 |
| [0054](0054-links-and-lost-logins.md) | A link asks for a new login at the provider and names the account once; a new issuer says who loses the login; an answer that this tab did not ask for is sent only after a click | Accepted (invisible characters, trips that were given up, tabs without a storage: addendum 2026-12-24) | 2026-12-24 |
| [0055](0055-only-names-that-were-in-use-are-held.md) | The name of a deleted site is held only when the site was published for a day; what counts as published; a wrong clock neither ends the hold of a former address of the app nor makes it last for years | Accepted | 2026-12-24 |
| [0056](0056-the-life-of-a-site.md) | The life of a site: four states and only a published one is served; the intention is written before the store does it; the end, the grace after it, and a wrong clock deletes nothing for good | Partly superseded by ADR 0078 (the site of an owner who may not host any more) | 2026-12-24 |
| [0057](0057-hosting-in-the-running-app.md) | Hosting in the running app: one task deletes files, a begun publish does not depend on its request, an upload finds its room before its first byte, limits, and what is compared at the start | Accepted (what one account can take from the others, which directory belongs to which database: addenda 2026-12-25; the pace of files and large archives: addendum 2026-12-26) | 2026-12-24 |
| [0058](0058-the-copy-of-an-account-has-the-files-of-its-sites.md) | The copy of an account has the files of its sites: a ZIP archive with `?files=true`, sent while it is read, the document last, and no archive at all when it breaks off; the names of deleted sites leave the database file after their files | Accepted | 2026-12-25 |
| [0060](0060-the-edge-process-and-its-file.md) | The `edge` process and the file that `app` writes for it: replaced as a whole, nothing about accounts, closed when it cannot be read; the port decides between LAN and internet; a signed cookie for one site and one password | Partly superseded by ADR 0072 (the group) and ADR 0073 (the longest wait of a client); the order of file and route: ADR 0063 | 2026-12-25 |
| [0061](0061-storage-limits-of-one-account.md) | One account can have its own limits for storage and for the size of its sites; one function decides what applies, also for a publish that the app finishes by itself | Accepted | 2026-12-25 |
| [0062](0062-usage-of-the-accounts.md) | Everybody sees what their sites use, and an admin sees it for all accounts, the most storage first, with the room on the disk | Accepted | 2026-12-25 |
| [0063](0063-the-password-of-a-site.md) | The password of a site, and how `app` writes the file for `edge`: write-only, hashed one at a time in the queue of the logins, first the file and then the routes, an old file is deleted when it says something that is over | Partly superseded by ADR 0072 (the group of `edge`) | 2026-12-25 |
| [0064](0064-the-page-of-a-text.md) | The server writes the page of a hosted text when it is saved: a lexer and a Markdown parser of our own, whose cost grows with the length of the text only, raw files that end in `.txt` | Accepted | 2026-12-25 |
| [0065](0065-a-site-from-an-archive.md) | A site from an archive: one ZIP becomes a whole version or none, unpacked while it arrives by a strict reader of our own; an archive needs an `index.html`; no TAR | Accepted (its limits as settings, and memory that all archives share, and the pace of files: addenda 2026-12-26) | 2026-12-25 |
| [0067](0067-texts-as-sites.md) | A text is a site whose version is stored and published in one request; its raw files are the text, the database has the title, the names and one entity tag; pages of another renderer are written again, a few at a time | Partly superseded by ADR 0071 (decision 1, a site can change what it is); pictures and the settings: ADR 0068 | 2026-12-25 |
| [0068](0068-pictures-in-texts.md) | Pictures in texts need the admin and the owner; texts have header sets of their own, the route file says which, so a ban counts at once; the sizes of texts are settings below fixed bounds | Accepted | 2026-12-25 |
| [0069](0069-edit-links-of-texts.md) | The edit link of a text: one for each, made and withdrawn by the owner, stored hashed; it reads and saves the text while it is online and does nothing else; the secret is in the fragment and in the header `Authorization: EditLink`; places and pace count for all links of an owner together | Accepted (ending all links with a reset or a sign-out: addendum 2026-12-26) | 2026-12-26 |
| [0070](0070-limits-of-connections-and-slow-clients.md) | `app` has a limited number of connections and of requests, with places of their own for strangers, accounts and the health check; whoever has kept it waiting the longest makes room | Accepted (slowness for each answer, room for the owner next to a stolen session: addendum 2026-12-26); the list of routes with kept places partly superseded by ADR 0075 | 2026-12-26 |
| [0071](0071-converting-texts-and-files.md) | A text becomes a site with files and back in one request; what a site is changes with its publish, and the edit link ends with the text; a file that gets another type needs a yes to that very text | Accepted | 2026-12-26 |
| [0072](0072-a-group-of-its-own-for-edge.md) | `edge` has a group of its own: that of the directory of its file, to which `app` gives the file | Accepted | 2026-12-25 |
| [0073](0073-ten-minutes-after-wrong-passwords-of-a-site.md) | Ten minutes at most after wrong passwords of a site; a /56 of IPv6 a minute as before | Accepted | 2026-12-25 |
| [0074](0074-a-text-that-can-be-read-once.md) | A text that can be read once: `edge` notes it with an empty file that can exist only once, Caddy sends the page only then, `app` follows and deletes; when nobody can know, nobody gets a text until the operator says what it is; no edit link next to it | Accepted (a page of its own while nobody can know: addendum 2026-12-27) | 2026-12-26 |
| [0075](0075-seeing-and-ending-single-sessions.md) | The owner sees the own sessions with times and the way of the login, and without a device or an address; ending a single one needs a step-up, signing out everywhere none; an admin ends all sessions of a person without disabling the account | Accepted | 2026-12-26 |
| [0076](0076-passwords-that-are-easy-to-guess.md) | A new password that is easy to guess is refused by rules of our own, without a list of leaked ones; passphrases pass, existing passwords go on working | Accepted | 2026-12-26 |
| [0077](0077-a-second-factor-that-the-instance-asks-for.md) | A setting asks admins or everybody for a second factor: without one an account sets one up, logs out or deletes itself, and nothing else; a passkey counts, what the provider says about its login does not; whoever turns it on needs one | Accepted | 2026-12-27 |
| [0078](0078-sites-without-the-right-to-host.md) | A site whose owner may no longer host it stays online for seven more days; the right is compared every minute, the time is used up once, and nothing is deleted | Accepted | 2026-12-29 |
| [0080](0080-a-deadline-for-the-second-factor.md) | Whoever lacks the second factor the instance asks for has 30 days for it by default, counted only while the app runs; then the account is locked until an admin releases it, and the last usable admin never is | Accepted | 2026-12-30 |
| [0081](0081-accounts-that-log-in-through-the-provider-only.md) | An admin restricts an account to the login through the provider: every other way in is removed, the database refuses new ones, and sessions and API tokens last only for some days after the last login there; an admin with a password always stays | Accepted | 2026-12-30 |
| [0082](0082-reports-about-sites.md) | Reports about sites: `edge` leaves each as a file, `app` makes cases of them for the moderators; a site that a moderator takes down is blocked, whatever its owner does | Accepted | 2026-12-30 |
| [0083](0083-sites-without-an-account.md) | Sites without an account: internal, 30 days at most, made and changed from the local network only, with a key that is shown once; one limit for all of them together | Accepted | 2026-12-30 |
| [0084](0084-moderation-and-blocklist.md) | What moderators do about a site: delete it, ban its owner, write to them; a blocklist of hashes, paths and texts that every way to publish is compared with; one appeal of the owner for each block | Accepted | 2026-12-31 |

ADRs 0001 to 0007 were written together (2026-11-16, issue
[#8](https://github.com/Mozra-the-great/stuffcloud/issues/8)) from decisions that had already
been taken in the SPEC drafts and the pull requests linked in each record. They add context,
consequences and alternatives; they do not change any decision. Where a record lists an
alternative that the SPEC does not name, the record says so.

## Status values

- **Proposed**: written down, not decided yet. The record names who decides and where.
- **Accepted**: decided; the code and the SPEC follow it.
- **Superseded by ADR NNNN**: replaced by a later record. The old record stays, with a link.
- **Partly superseded by ADR NNNN**: a later record replaces some of the decisions, named in
  the status line; the others stay accepted. The old record's text stays as it was.
- **Deprecated**: no longer applies and has no replacement.

A record can carry open points inside an accepted decision (for example the SQLite driver in
ADR 0001). They are listed under "Open points" with the issue that closes them.

## Numbering and adding a record

- Numbers are four digits, assigned in the order records are written. Never reuse or renumber
  one; links depend on it.
- Spike and decision records of later issues continue from `0008`: the animation runtime
  (T-02, [#10](https://github.com/Mozra-the-great/stuffcloud/issues/10), written as ADR 0008),
  the PDF compression
  spike (T-13, [#18](https://github.com/Mozra-the-great/stuffcloud/issues/18)), background
  removal (T-16, [#21](https://github.com/Mozra-the-great/stuffcloud/issues/21)), the GrapesJS
  spike (B-01, [#63](https://github.com/Mozra-the-great/stuffcloud/issues/63)) and any other
  decision that is expensive to reverse. The numbers are not reserved; the next free one wins.
- A decision that follows from an accepted record and only fills a gap in it (the SQLite
  driver, A-01 [#31](https://github.com/Mozra-the-great/stuffcloud/issues/31)) is an
  **Addendum** section at the end of that record, with its own date and PR, instead of a new
  record. The original text stays as it was.
- To change a decision, write a new record, set the old one to `Superseded by ADR NNNN` (or
  `Partly superseded by ADR NNNN`, naming the replaced decisions, when the rest still holds)
  and add the same note to the index. The new record lists what it supersedes under the
  status line.

How to add one:

1. Copy the template below to `docs/adr/NNNN-short-title.md` (lower-case, hyphens).
2. Fill every section. "Alternatives considered" names what was rejected and why; leave
   nothing as "TODO". If something is not decided, set the status to `Proposed` and say who
   decides and where.
3. Link the SPEC sections and the pull requests or issues the decision comes from.
4. Add a row to the index above, and, if the decision changes what the SPEC says, update the
   SPEC in the same PR.
5. Add a changelog fragment in `changelog.d/` (CONTRIBUTING.md, "Workflow").

Write in English, keep it short, and state facts that can be checked (SPEC section, PR,
issue). Do not record a decision here that has not been taken elsewhere first.

## Template

```markdown
# ADR NNNN: Title

- Status: Proposed | Accepted | Superseded by ADR NNNN | Deprecated
- Date: YYYY-MM-DD (when the decision was taken)
- Decided in: SPEC section, pull request or issue where the decision was taken

## Context

The forces at play: requirements, constraints, what the SPEC says, why a decision is needed.

## Decision

What is decided, in full sentences. One decision per record; list its parts if it has some.

## Consequences

- Positive: what gets easier or safer.
- Negative: what gets harder, what it costs, what has to be enforced elsewhere (tests, CI).

## Open points

Anything not decided yet, with the issue or owner question that decides it.
(Write "None." if there is nothing.)

## Alternatives considered

- **Alternative**: why it was rejected.

## Links

- SPEC sections, pull requests, issues, other ADRs.
```
