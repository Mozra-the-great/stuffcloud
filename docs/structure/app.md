# `crates/app`

LAN API (axum) and command line, the binary `stuffcloud-app`.

## Base (`src/`)

- `access.rs`: every route is registered with its requirement; guard, startup check against OpenAPI, permissions
  document
- `bootstrap.rs`: bootstrap of an empty database (+ the bootstrap token)
- `config.rs`: config (env + _FILE)
- `connections.rs`: the HTTP server: how many connections, how long it waits for a head, an answer and a stop; ADR 0070
- `health.rs`: liveness and readiness
- `maintenance.rs`: periodic purge, and logins through the provider that lie in the future (ADR 0081)
- `metrics.rs`: Prometheus metrics
- `middleware.rs`: middleware of every route, the access log line
- `open_table.rs`: the bounded in-memory table behind `ceremonies.rs` and `single_sign_on.rs`
- `openapi.rs`: OpenAPI (utoipa)
- `problem.rs`: problem details
- `request_body.rs`: how large the body of each route may be, #532
- `request_places.rs`: places for requests of strangers, accounts and probes, how slowly a JSON body may come; ADR 0070
- `resource.rs`: resource conventions
- `sampler.rs`: rate-limited log lines
- `server.rs`: the router (`table`) and the signal to stop
- `settings.rs`: the settings groups, shared with `cli_settings.rs`
- `state.rs`: shared state of the handlers
- `telemetry.rs`: structured logs
- `turned_away.rs`: the count and the log line of clients that were too slow or found no place
- `waiting.rs`: who has kept the server waiting for the longest

## Accounts and sessions (`src/`)

- `account_archive.rs`: the export with the files of the sites, a ZIP archive; ADR 0058
- `account_data.rs`: the export, sent while it is read
- `account_deletion.rs`: deleting an account; ADR 0045
- `account_limits.rs`: the limits of one account, shared with `cli_limits.rs`
- `account_sign_in.rs`: whether a person logs in through the provider only, shared by the routes and
  `cli_user.rs`; ADR 0081
- `account_usage.rs`: what all accounts use and the room on the disk, shared with `cli_usage.rs`; ADR 0062
- `accounts.rs`: login, register, reset, password change, profile
- `admin_accounts.rs`: the accounts of persons for an admin, shared by the routes and `cli_user.rs`
- `audit_api.rs`: reading the audit log, shared with `cli_audit.rs`
- `auth.rs`: session cookie + CSRF middleware, the only place that sets cookies
- `held_time.rs`: for how much of the time one account may hold the places that texts share; ADR 0067
- `invitations.rs`: admin invitations + reset links
- `password.rs`: Argon2id, dummy hash, offline breached list, the check for passwords easy to guess; ADR 0076
- `session_list.rs`: the list of the own sessions, ending one, ending all of a person, shared with `cli_sessions.rs`;
  ADR 0075
- `sessions.rs`: session endpoints
- `sign_in_changes.rs`: what changed about the own login: route + CLI; the mails are sent by `mail.rs`
- `text_answers.rs`: answers with a text: their places, how slow a client may be, and how long one account may hold one
- `text_shares.rs`: how much memory a text takes and how much there is, by the sizes that the admin allows; ADR 0067
- `throttle.rs`: login throttles
- `token_api.rs`: the routes of `tokens.rs`
- `tokens.rs`: API tokens and service accounts: secrets, the grant check, per-token pace; shared by the routes and the
  CLI

## Second factor and passkeys (`src/`)

- `ceremonies.rs`: open passkey ceremonies, in memory, each answered once
- `passkey_api.rs`: the routes of `passkeys.rs`
- `passkeys.rs`: relying party, passkey operations shared by routes and CLI
- `second_factor.rs`: TOTP enrolment, recovery codes, the second login step, step-up

## Single sign-on (`src/`)

Operator guide: `docs/OIDC.md`.

- `identities.rs`: linked accounts, shared by the routes and `cli_identities.rs`
- `oidc_api.rs`: the routes of single sign-on
- `provider_client.rs`: the only outbound requests besides mail: to the origin of the issuer, bounded
- `single_sign_on.rs`: what is known of the provider, open logins, the exchange of a code
- `tls_provider.rs`: the cryptography of the TLS connection of `provider_client.rs`

## Mail (`src/`)

- `mail.rs`: the optional mailer: in-memory queues, worker, places by sort of mail, retries, secret references
- `mail_api.rs`: `GET /features`, `POST /auth/password-reset/request`
- `mail_factor.rs`: the reminder to somebody whose time to set up a second factor is nearly over; ADR 0080
- `mail_hosting.rs`: the mail to an owner who may no longer host sites that are online; ADR 0078
- `mail_waiting.rs`: the mails that wait in memory for a retry

## Secrets (`src/`)

- `secrets.rs`: the vault: the only place that reads the secrets key, draws a nonce and decrypts
- `secrets_api.rs`: status, rewrap

## Hosting (`src/`)

- `anonymous_sites.rs`: sites without an account: making one, and what its key can do; ADR 0083
- `archive_trial.rs`: what is in an archive for a site, and whether a site can have it; ADR 0065
- `blocklist.rs`: the entries of the blocklist, shared with `cli_blocklist.rs`; ADR 0084
- `content_check.rs`: compares a version with the blocklist before it goes online, reads the hashes of a blocked site;
  ADR 0084
- `edge_file.rs`: the file that tells `edge` which sites have a password, which texts can be read once, and its keys;
  ADR 0063, ADR 0074
- `edit_links.rs`: the edit link of a text: making and withdrawing one, shared by the routes and `cli_sites.rs`; ADR 0069
- `held_names.rs`: the names held after a deletion, shared with `cli_zones.rs`
- `hosting.rs`: the open store, places for uploads and for other calls, paces, free room, what a store error means; ADR 0057
- `hosting_loss.rs`: what the API says about sites whose owners lost the right to host; ADR 0078
- `incoming.rs`: the body of an upload: exactly as long as announced, never endless or crawling
- `publisher.rs`: who puts files into a site, an account or whoever has its key, and whose limits count; ADR 0083
- `report_files.rs`: takes the reports about sites over that `edge` left, and trusts nothing in that directory; ADR 0082
- `reports.rs`: what moderators see and do about reported sites, the ban of an owner; shared with `cli_reports.rs`;
  ADR 0082, ADR 0084
- `site_archive.rs`: a new version from one archive; ADR 0065
- `site_blocks.rs`: the block of a site as a document, the appeal of its owner, shared with `cli_reports.rs` and
  `cli_sites.rs`; ADR 0084
- `site_conversions.rs`: a text becomes a site with files; ADR 0071
- `site_files.rs`: the routes of versions and files, the publish that outlives its request
- `site_passwords.rs`: the password of a site and new keys, shared by the routes and `cli_sites.rs`; ADR 0063
- `site_routes.rs`: keeps the route files as the database says; ADR 0050
- `site_texts.rs`: texts as sites: read, store and publish one, write old pages again; ADR 0067
- `site_work.rs`: what the app does by itself: ends, deletions, cut-off publishes; the only place that deletes sites in
  the store
- `sites.rs`: the routes of sites for owners and admins, shared with `cli_sites.rs`; ADR 0057
- `stranded.rs`: the answer that lists sites in the way, the check of the app address at the start
- `strangers.rs`: clients that host without an account: only from the local network, their paces and places; ADR 0083
- `text_reads.rs`: what `edge` has noted: which texts were read that could be read once, and when nobody can know; ADR
  0074
- `zones.rs`: the zones, shared by the routes and `cli_zones.rs`; ADR 0047

## Command line (`src/`)

`cli.rs` reads the arguments; a group of commands has its own file. `cli_*_tests.rs` hold their tests and the parity
with the OpenAPI document.

- `2fa-status`, `2fa-reset`: `cli.rs`
- `audit list`: `cli_audit.rs`
- `blocklist ...`: `cli_blocklist.rs`
- `caddyfile`: `cli.rs`, prints `docker/caddy/serving.caddy`
- `healthcheck`: `cli.rs`
- `identity ...`: `cli_identities.rs`
- `invitation list|create|revoke`: `cli_invitations.rs`
- `limits get|put`: `cli_limits.rs`
- `openapi`: `cli.rs`
- `passkey ...`: `cli_passkeys.rs`
- `permissions`: `cli.rs`
- `report ...`, `site-block ...`: `cli_reports.rs`
- `reset-link`: `cli.rs`
- `secrets generate-key|status|rewrap`: `cli_secrets.rs`
- `serve`: `cli.rs`
- `service-account ...`: `cli.rs`, tests in `cli_token_tests.rs`
- `session ...`: `cli_sessions.rs`, tests in `cli_sessions_tests.rs`
- `settings get|put|delete <group>`: `cli_settings.rs`
- `sign-in-changes`: `cli_sign_in_changes.rs`
- `site ...`: `cli_sites.rs`
- `token ...`: `cli.rs`, tests in `cli_token_tests.rs`
- `usage list|disk`: `cli_usage.rs`
- `user ...`: `cli_user.rs`, tests in `cli_user_tests.rs`
- `version`: `cli.rs`
- `zone ...`: `cli_zones.rs`

## Tests (`tests/`)

- `archive_memory.rs`: the memory of a large archive, a process of its own
- `callsite_interest.rs`: why a test that reads the log has a subscriber on every thread
- `json_memory.rs`: what a JSON body costs in memory, a test binary of its own (Linux)
- `logging.rs`: log redaction, a test binary of its own
- `text_memory.rs`: what the body of a text costs in memory, a test binary of its own (Linux)

One test binary, `tests/integration/`:

- `account_archive.rs`: the export with the files of the sites
- `account_data.rs`: export and deletion of an account
- `account_files.rs`: what becomes of the files of the sites when an account is deleted
- `accounts.rs`: enumeration, sign-up modes, throttles, reset
- `anonymous_sites.rs`: sites without an account: what a key opens and what not, from where, how much and for how long; ADR 0083
- `appearance.rs`: the settings group `appearance`
- `audit.rs`: the audit log
- `auth.rs`: cookies/CSRF of every route
- `authz.rs`: permission matrix of every route x caller
- `bodies.rs`: the largest document of every route, and one byte too many
- `common.rs`: shared helpers
- `conventions.rs`: the resource conventions of ADR 0010, through the router
- `easy_passwords.rs`: passwords that are easy to guess, on every way to set one; ADR 0076
- `edit_links.rs`: the edit link of a text: what it opens, what it cannot do, and every attack through one; ADR 0069
- `ended.rs`: requests whose session or token ends while they run, #327
- `factor_deadline.rs`: accounts whose time for a second factor is over: login, sessions, tokens, release,
  the last admin;
  ADR 0080
- `fake_provider.rs`: a provider that can misbehave, for `oidc.rs`
- `hosted.rs`: the scene of `sites.rs`, `site_store.rs`, `site_archive.rs`, `account_archive.rs` and
  `account_files.rs`: a real store that can fail or stop at each step
- `hosting_loss.rs`: owners who lose the right to host: every way to lose it, the end, the return, the mail; ADR 0078
- `legal.rs`: the settings group `legal`, the facts of the privacy page
- `limits.rs`: the limits of one account
- `mail.rs`: the reset mail end to end + the `smtp` group
- `moderation.rs`: blocks, bans, appeals and the blocklist, on every way to publish; ADR 0084
- `oidc.rs`: single sign-on against `fake_provider.rs`
- `operations.rs`: probes, metrics, router errors, security headers, limits
- `passkeys.rs`: passkeys end to end
- `process.rs`: the binary as a process
- `provider_only.rs`: accounts that log in through the provider only: every way in, the days after the last login,
  who cannot be restricted; ADR 0081
- `reports.rs`: reports about sites, from the file of `edge` to the block and its end; ADR 0082
- `required_factor.rs`: accounts without the second factor the instance asks for, with real logins; ADR 0077
- `second_factor.rs`: the second factor end to end
- `secrets.rs`: canary, rotation, missing key, races
- `session_cookies.rs`: which answers clear the session cookie, #308
- `session_list.rs`: the list of the sessions, ending one and all of a person, #512
- `sign_in_changes.rs`: the list and the mails about a changed login
- `site_archive.rs`: a site from an archive: the corpus, crashes and faults at every step
- `site_conversions.rs`: a text becomes a site with files and back: types, races, crashes; ADR 0071
- `site_passwords.rs`: the password of a site end to end
- `site_routes.rs`: the route files end to end
- `site_store.rs`: crashes at each step, broken disks, slow and parallel uploads, the passes of the app
- `site_store_id.rs`: which directory belongs to which database; a disk that is not mounted, the hand-over
- `site_texts.rs`: texts end to end: limits, broken disks, crashes, old pages
- `sites.rs`: hosted sites end to end, limits, whose site it is
- `slow_clients.rs`: clients that keep places, on a real socket; ADR 0070
- `texts_once.rs`: texts that can be read once, through the API; ADR 0074
- `tokens.rs`: API tokens end to end
- `tool_switches.rs`: the settings group `tools`
- `totp_secrets.rs`: encrypted TOTP secrets, #350
- `usage.rs`: what the accounts use, the room on the disk
- `users.rs`: account administration
- `zones.rs`: zones and what would strand sites
