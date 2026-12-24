# stuffcloud

Self-hosted toolbox (client-side tools) + one-click static hosting. Full spec: `docs/SPEC.md`.

## Type

Greenfield project (public, GPL-3.0).

## Stack

Rust backend (Cargo workspace: `axum`, `tokio`, SQLite) + Svelte/Vite frontend
(TypeScript strict), Caddy, Docker Compose. See `docs/SPEC.md` sections 4 and 14.
Exists so far: `crates/core` (validation, no I/O), `crates/db` (SQLite, migrations),
`crates/mail` (SMTP transport and message builder), `crates/passkey` (check of WebAuthn answers), `crates/oidc` (check of what an OpenID provider answers), `crates/storage` (files of hosted sites), `crates/app` (LAN API), `fuzz/` and the `web/` scaffold. `edge` and `cli` are added in the
phase that needs them; each new crate inherits `[workspace.lints]` (`[lints] workspace = true`).

## Structure

```
crates/core/    domain types + validation (SafeRelPath, Subdomain), API building blocks (etag,
                query, body + field errors, settings shapes), hidden_char (the characters that do not show, from the Unicode data), auth building blocks (token,
                authorization: the Authorization header (only a well-formed Bearer skips CSRF),
                cookie: `__Host-` cookies + `SetCookie` + Cookie lookup, csrf: Origin + CSRF
                check, session: timeouts, roles; authorisation: scope = permission names + token
                scopes, policy = the permission matrix + `decide`, hosting = zone rules `may_host`), account
                building blocks (account: login names, e-mail addresses, password policy, action bodies;
                throttle: backoff rule; client_ip: trusted proxies + X-Forwarded-For + unlisted-proxy detection),
                mail building blocks (smtp: the `smtp` settings group + secret references, mail: DE/EN mail
                texts, request document, retry schedule), second-factor building blocks (base32, totp: RFC 6238
                codes, drift window, replay rule, otpauth URI, recovery: recovery codes, second_factor: login
                challenge numbers, step-up window, request documents), API tokens (api_token: secret format +
                visible prefix, token names, expiry timestamps, the `TokenSpec` shape, `check_grant`: subset +
                expiry rules; throttle::Pace: per-token rate), write-only secrets (secret: `Secret`, the `ref|value|stored`
                field, binding fields; keyring: key file + XChaCha20-Poly1305 with a given nonce),
                passkey (relying party of the app address, passkey ids and names, request documents),
                account administration (admin_account: role + state of a person, the query of the list, the rule of the
                last usable admin; ADR 0033), audit (the query of the audit log, its retention; ADR 0035), list_query (what the
                queries of lists share: strict, percent-decoded), tool_switches (the settings group `tools` + `TOOL_IDS`, one line
                per tool; ADR 0038), oidc (the settings group `oidc`, addresses of a provider, roles from groups; ADR 0043), oidc_login (request documents and limits of a login through it),
                headers and content_type (the tables of docs/security/hosting.md), site_route (the file that switches a site on, what has to change; ADR 0050), caddy (the text of docker/caddy/serving.caddy; ADR 0049),
                account_limits (what an account may have, over the group `quotas`; ADR 0053), zone (domains, sub-levels, the document of a zone, derived names, the hold of a name; ADR 0047), site_state (the life of a site: states, versions, the grace clock; ADR 0056), lifetime (how long a site may last, the settings group `lifetimes`), held_name (the query of the held names), no I/O
  tests/        properties.rs, api_properties.rs, auth_properties.rs, policy_properties.rs, account_properties.rs, mail_properties.rs, second_factor_properties.rs, api_token_properties.rs, secret_properties.rs, passkey_properties.rs, admin_account_properties.rs, audit_properties.rs, oidc_properties.rs, zone_properties.rs, hidden_char_properties.rs, site_state_properties.rs (proptest), regression.rs (attack corpus)
crates/db/      SQLite (rusqlite, WAL): migrations/ + runner, resource store, audit log, bootstrap,
                caller.rs (`acting_as`: every write transaction checks the caller's session or token first; the
                one place that opens them), auth.rs (users, hashed sessions, timeouts, rotation, session cap, security audit events),
                accounts.rs (passwords, registration, invitations, reset tokens, reset tokens for mail),
                tokens.rs (API tokens: hashed secrets, scopes, expiry, last use, rotation; service accounts)
                second_factor.rs (TOTP credential with replay guard, per-code salted recovery codes, sign-in challenges,
                step-up mark, pending enrolment bound to a session and expiring, wrong-code count),
                secrets.rs (write-only secrets: ciphertexts only, written with their resource, versions in the ETag, rewrap),
                totp_secrets.rs (TOTP secrets under the same keys through core's `SecretCipher`, plain without a key, rewrap, removing old plain text),
                passkeys.rs (passkeys: counter, names, last way in; each write reads the passkey again),
                sign_in_changes.rs (what the owner is told about a changed way to log in or API token: written in the transaction of the change, limits per kind, due mails and their retries, accounts take turns; ADR 0040, ADR 0042),
                identities.rs (accounts of a provider: login, role from the groups, link, unlink, step-up; ADR 0043),
                admin_accounts.rs (what an admin does with persons: list, role, disabling; the last usable admin stays;
                `is_disabled` guards every start of a session and every token write; ADR 0033),
                audit_log.rs (pages of the audit log with filters, the purge by age), account_data.rs (`TABLES`: every column, what the
                export does with it, whose the row is; a new table or column is added there), account_deletion.rs (deleting a
                person, cleaning the file afterwards; ADR 0045),
                account_limits.rs (the limits of one account), zones.rs (zones and what a write would strand), sites.rs (names, visibility and holds of sites, names per account; ADR 0047), site_life.rs (their states, ends and versions, the files that have to go; ADR 0056), held_names.rs (the held names for an admin), app_addresses.rs (the hold of former addresses of the app),
                routes.rs (which route files there should be, hooks that notice writes to zones and sites; ADR 0050),
                files.rs (database files owner-only on Unix, `exposed_files` for the warning at `serve`)
crates/mail/    optional mailer, delivery side (lettre): message.rs (the message, injection-proof), transport.rs
                (`Transport` seam, errors without server text, `Recording` for tests), smtp.rs (STARTTLS/TLS with
                rustls + ring, system roots; ring has no post-quantum key exchange and stays on purpose, ADR 0015
                addendum 2026-12-09; never call the deprecated `ring::default_provider()`); tests/transport (fake SMTP servers)
crates/passkey/ check of WebAuthn answers (`webauthn-rs-core` behind one seam, plus a strict reader of our own, ADR 0034), no clock, randomness or storage;
                tests/authenticator: software authenticator, shared with app
crates/oidc/    check of what an OpenID provider answers (ADR 0043): discovery, keys, ID token, the texts of the two requests; `jsonwebtoken`
                checks the signature only; no connection, clock, randomness or storage; tests/provider: software provider
crates/storage/ files of hosted sites (ADR 0048): backend.rs (the trait `StorageBackend`: drafts, publish, limits), index.rs (name collisions,
                usage), fs/ (the file system: folder.rs, the only place that touches the disk, opens names relative to directory handles and never through a
                link; mod.rs drafts, the swap, recovery, trash; upload.rs one file on its way in; tree.rs walks); src/fs_tests.rs crashes and fails every single step;
                tests/contract (the suite for every backend), tests/hostile (planted links, pipes, races)
crates/app/     LAN API (axum): config (env + _FILE), resource conventions (resource.rs), problem
                details, access.rs (every route is registered with its requirement; guard, startup
                check against OpenAPI, permissions document), auth.rs (session cookie + CSRF middleware, the only place that sets
                cookies), sessions.rs (session endpoints), accounts.rs (login, register, reset, password
                change, profile), invitations.rs (admin invitations + reset links), password.rs (Argon2id,
                dummy hash, offline breached list), throttle.rs (login throttles), maintenance.rs (periodic
                purge), mail.rs (the optional mailer: in-memory queues, worker, places by sort of mail, retries, secret references), mail_waiting.rs (the mails that wait in memory for a retry),
                second_factor.rs (TOTP enrolment, recovery codes, the second login step, step-up),
                mail_api.rs (`GET /features`, `POST /auth/password-reset/request`), sampler.rs (rate-limited log lines),
                tokens.rs (API tokens and service accounts: secrets, the grant check, per-token pace; shared by
                the routes and the CLI), token_api.rs (their routes), secrets.rs (the vault: the only place that reads the
                secrets key, draws a nonce and decrypts), secrets_api.rs (status, rewrap), ceremonies.rs (open passkey ceremonies, in memory, each answered once),
                open_table.rs (the bounded in-memory table behind ceremonies.rs and single_sign_on.rs), provider_client.rs + tls_provider.rs (the only outbound requests besides mail: to the origin of the issuer, bounded), single_sign_on.rs (what is known of the provider, open logins, the exchange of a code),
                oidc_api.rs (their routes), identities.rs + cli_identities.rs (linked accounts, routes and CLI; operator guide `docs/OIDC.md`),
                passkeys.rs (relying party, passkey operations shared by routes and CLI), passkey_api.rs (their routes), cli_passkeys.rs, sign_in_changes.rs (what changed about the own login: route + CLI; the mails are sent by mail.rs), admin_accounts.rs (the accounts of persons for an
                admin, shared by the routes and `cli_user.rs`), audit_api.rs (reading the audit log, shared with `cli_audit.rs`), account_data.rs (the export, sent while it is read), account_deletion.rs (ADR 0045), site_routes.rs (keeps the route files as the database says; ADR 0050), stranded.rs (the answer that lists sites in the way, the check of the app address at the start), zones.rs (the zones, shared by the routes and `cli_zones.rs`; ADR 0047), account_limits.rs (the limits of one account, shared with `cli_limits.rs`), held_names.rs (the names held after a deletion, likewise), health/metrics, telemetry, bootstrap (+ the bootstrap token),
                OpenAPI (utoipa), CLI (`serve`, `healthcheck`, `openapi`, `permissions`, `reset-link`, `2fa-status`, `2fa-reset`, `sign-in-changes`,
                `token ...`, `service-account ...`, `passkey ...`, `identity ...`, `user ...`, `limits get|put`, `settings get|put|delete <group>`, `zone ...`, `invitation list|create|revoke`, `audit list`, `secrets generate-key|status|rewrap`; cli_token_tests.rs, cli_user_tests.rs: their tests + the CLI/OpenAPI parity of tokens);
                tests/integration (router, auth: cookies/CSRF of every route, authz: permission matrix of
                every route x caller, accounts: enumeration, sign-up modes, throttles, reset, mail: the
                reset mail end to end + the `smtp` group, tokens: API tokens end to end, secrets: canary, rotation, missing key, races, users: account administration, audit: the audit log, zones: zones and what would strand sites, oidc: single sign-on against fake_provider.rs, log redaction, process)
docker/app/     Dockerfile (distroless, non-root) + bootstrap.dev.json for the dev stack (reserved names, open sign-up, `smtp` group for Mailpit)
web/            pnpm workspace (Node 24, own lockfile; the backend never depends on it)
  apps/web/     Svelte + Vite SPA (static build): src/styles (fonts.css, theme.css: base styles; every token is kern's `--k-*`, an app-local `--sc-*` token exists only while it waits for a kern issue),
                src/app (app shell, router, pages, mascot and sticker art URLs read from kern's package,
                tool registry + `ToolFrame`; `shown-tools.svelte.ts` the tools without the switched-off ones, `tool-switches.ts` (lazy) asks the server, ADR 0038), src/sw (offline service worker `/sw.js`, ADR 0017; emitted by scripts/service-worker.ts), src/tools/<id>/ (one directory per tool: manifest.ts + Tool.svelte),
                src/account (login, second step, registration, password reset and change, account page; `step-up.ts`: the confirmation of an older session, shared; `second-factor/`: set-up, recovery codes, turning off, with the QR code of `src/tools/qr`, #347; `session.ts`: the session store on the API client; read only on these pages, ADR 0028; `fragment.ts`: the secret of a link leaves the address first, ADR 0030; passkeys: `webauthn.ts` the browser prompt and byte conversion, `ceremony.ts` and `passkey.ts` sign-in and step-up, `passkey-text.ts` what went wrong and what to do next, `PasskeyOffer.svelte` the button or the reason there is none, `passkeys/` the page `/account/passkeys`; `provider/`: the sign-in through a provider, `trip.ts` the way there and back, `trip-mark.ts` its entry in the storage of the tab, which the shell ends, `Return.svelte` the page `/login/oidc`, `Links.svelte` and `links.ts` the page `/account/provider`; `data/`: the page `/account/data`, the copy and the deletion of the account, #41, and the question that the admin area shares; `tokens/` the page `/account/tokens` of the own API tokens (#418) and what the admin area shares with it: `tokens.ts` (`TokenApi`: whose tokens), `token-form.ts` (rights in words, which a role can give), `TokenDesk.svelte`; `desk/` what every page with a list shares: `desk.svelte.ts` its state (what an answer that changed nothing says, lost answers, focus), `lists.ts` reading a list and why a write changed nothing, `DeskFrame.svelte`, `Step.svelte`, `Ask.svelte` the question, `Once.svelte` a link or secret shown once; nothing here imports `src/admin` (a test checks it); its `.ts` files are mutated like src/tools; never imported by a tool),
                src/admin (the admin area, #39: `Admin.svelte` the frame, `pages.ts` the pages, each a lazy chunk; `settings.ts` reads and writes a settings group with ETag, dry run and conflict, `groups.ts`, `smtp.ts` and `oidc.ts` describe the groups, `secret-field.ts` where a secret comes from, `SettingsForm.svelte` is the one form for all of them, `secrets.ts` the state of the stored secrets, `people.ts` the accounts of persons, `tools.ts` the tool switches, `zones.ts` and `zones/` the zones (#46), `limits.ts` and `limits/` the limits of one account, `audit.ts` the audit log and the names of its actions (a test compares them with the Rust sources: a new action needs a name there), `actor.ts` who acted; the pages with a list are built on `src/account/desk` and `src/account/tokens`; `Finder.svelte` and `filters.ts` the filters of a long list, closed at first; `resources.ts`, `links.ts`, `service-accounts.ts`, `tokens.ts` the tokens of one or of all accounts; a new page is also added to `ACCOUNT_PAGES` of the e2e privacy check; mutated like src/tools, never imported by a tool),
                src/pdf (what the PDF tools share: engine on pdf-lib, workers + pools, pictures on pdf.js,
                page grid on kern's SelectGrid, ZIP writer; ADR 0013; the network scan covers it like src/tools),
                src/images (what the image tools share: sniffing the header, formats, limits, the RGBA `Raster`, the browser codec; ADR 0019; the AVIF header reader and encoder, the PNG optimiser (jSquash WASM) and the per-format metadata filters `strip.ts`; ADR 0021; author and copyright kept on request: `metadata-blocks.ts` finds the blocks, `*-credits.ts` read them, `attach-exif.ts` writes a new EXIF block; ADR 0029; scanned and mutated like src/tools),
                tools.config.json (disabled tools), perf-budgets.json (budgets of the shell and of `pages`, Lighthouse minimums), scripts/ (check-tools, new-tool, perf-budget + check-budgets, lighthouse),
                stryker.config.mjs + vitest.stryker.config.ts (mutation testing; shared options and the scope helper in web/stryker.shared.mjs),
                src/i18n (shell catalogues messages/{de,en}.ts: app chrome, shared strings and `tool.<id>.name|description|keywords`; scope.ts `defineMessages`; tools/<id>.ts = the tool's own texts, de + en, typed keys, loaded with the tool's lazy chunk; shared/pdf.ts = what the PDF tools share; pages/account.ts = the texts of the account pages, pages/passkeys.ts = of the passkey page, pages/provider.ts = of the way back from a provider and of the linked account, pages/data.ts = of the copy and the deletion of an account, pages/tokens.ts = of the own API tokens and of every page with a list, pages/admin.ts = of the admin area, pages/audit.ts = of the audit log, pages/zones.ts = of the zones; CI check), src/gallery (component gallery),
                src/assets/fonts (self-hosted), src/assets/models (the U²-Netp model of `image-background` with its Apache-2.0 text, ADR 0024; fetched by the worker at the first cut), bench/ (animation benchmark: `node bench/run.ts bench|verify|size`),
                perf/ (large-file measurements: `pnpm e2e:build && node perf/pdf-large.ts` and `node perf/image-large.ts`; the memory of two 50-megapixel edits: `node perf/image-memory.ts`; the picture kinds of `pdf-compress` (CCITT, JBIG2, JPEG 2000, indexed, CMYK; ADR 0022 addendum), about a minute: `node perf/pdf-compress-kinds.ts`, grey ones with a profile: `node perf/pdf-compress-grey.ts`; the background-removal spike: `node perf/background-models.ts --model <file> --kind u2netp|birefnet-lite` on the generated set `perf/background-set.ts`),
                e2e/ (Playwright: specs/, support/ privacy check + axe gate + keyboard helpers + passkeys (virtual authenticator, stub), app/ test-only tools; README.md)
  packages/tools/       manifest schema + `defineTool`, capabilities, stickers, worker pool (`createWorkerPool`, `serveWorker`)
  packages/api-client/  typed client + OpenAPI generation script (generated file comes with app)
  tests/        lint-config test (a deliberate `any` must fail lint)
fuzz/           cargo-fuzz targets, seeds, dictionary (own workspace, nightly)
Cargo.toml      workspace, lint set, release profile (overflow checks on)
deny.toml       cargo-deny: advisories, GPL-compatible licenses, sources
rust-toolchain.toml  pinned stable (same as rust-version in Cargo.toml)
.github/        workflows (ci, deep-tests, claude review, workflow-lint, secret-scan), rulesets, templates
scripts/ci/     label script (opt-in via LABELS_ENABLED), npm license gate (license_gate.py,
                license-policy.toml), THIRD-PARTY.md generator (third_party.py), container
                hardening gate (check_container_hardening.py), dev stack smoke test
                (dev_stack_smoke.py), login through a real authentik (authentik_login.py), cookie scope gate (check_cookies.py: Rust, Cargo.toml, Caddyfiles, web/),
                crypto misuse gate (check_crypto.py: reviewed call sites of salts, literal keys, SHA-2;
                SHA-1 only for the HMAC of TOTP; no MD5), operator-domain gate (check_operator_domains.py: domains and e-mail addresses
                from the Actions secret/variable STUFFCLOUD_FORBIDDEN_DOMAINS, reduced check without it), mutation
                gate (mutation_gate.py + requirements-mutmut.txt/.in: mutmut over these scripts, config in
                the root pyproject.toml), changelog fragments (changelog.py: check + collect), tests
changelog.d/    one changelog fragment per PR, collected into CHANGELOG.md at a release; README.md: format and rules
compose.dev.yml local dev stack (Caddy, app, Mailpit, `connector` in the place of the tunnel connector, ADR 0051; `edge` joins with H-19); docker/caddy/
                Caddyfile.dev, serving.caddy (generated: what Caddy serves and with which headers, ADR 0049), sites/ (three made-up sites), Dockerfile (web build baked in); .env.example
compose.authentik.yml  the login against a real authentik (app, authentik, its database, a proxy; no way out, secrets made for the run); docker/authentik/
                blueprints, Caddyfile, bootstrap.json; driven by scripts/ci/authentik_login.py (docs/OIDC.md)
tests/serving/  headers, content types and isolation of the serving layer against a real Caddy (Python, job `dev-stack`); browser_stack.py: the same Caddy over TLS for
                web/apps/web/e2e/serving/ (Playwright, `pnpm --filter @stuffcloud/web e2e:serving`: isolation, service workers and the warning page in both browsers)
docs/           SPEC.md, ACCOUNT-DATA.md (what is stored about an account, table by table; a test compares it), ACCESSIBILITY.md (a11y gate, keyboard map), adr/ (architecture decision
                records), api/ (openapi.json generated from `app`, problems.md: the problem types),
                security/hosting.md (threat model, header sets and content-type table; a change there changes code and tests in the same PR),
                THIRD-PARTY.md (generated),
                OIDC.md (operator guide of single sign-on), THIRD-PARTY-ASSETS.md, design/ (frozen reference), TEMPLATE-SETUP.md
```

## Commands

```sh
cargo fmt --all && cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-targets          # unit, property, regression tests
cargo llvm-cov --workspace --fail-under-lines 95 --fail-under-regions 95
cargo mutants --workspace --all-features      # every mutant must be caught
cargo deny check && cargo deny --manifest-path fuzz/Cargo.toml check
cargo +nightly-2026-11-01 fuzz run safe_rel_path fuzz/corpus/safe_rel_path \
    fuzz/seeds/safe_rel_path -- -dict=fuzz/dicts/stuffcloud.dict -max_total_time=60
python -m unittest discover -s scripts/ci -p "test_*.py"   # CI helper tests (Python 3.11+)
python -m pip install --require-hashes --no-deps -r scripts/ci/requirements-mutmut.txt   # once (Linux/macOS/WSL; mutmut needs fork)
python -m coverage run -m unittest discover -s scripts/ci -p "test_*.py" && python -m coverage report   # line + branch coverage of the helpers (pyproject.toml, floor 99 %)
mutmut run && mutmut export-cicd-stats && python scripts/ci/mutation_gate.py   # every mutant of scripts/ci/*.py must be caught (mutmut: pyproject.toml); `mutmut results`, `mutmut show <name>`
python scripts/ci/check_cookies.py            # no cookie with a Domain attribute, Set-Cookie only in app/src/auth.rs, no document.cookie
python scripts/ci/check_crypto.py             # crypto in product code only at the reviewed call sites (ALLOWLIST with reasons)
STUFFCLOUD_FORBIDDEN_DOMAINS=... python scripts/ci/check_operator_domains.py   # no operator domain or e-mail address in tracked files (list never in the repo; CONTRIBUTING.md)
python scripts/ci/changelog.py check --base origin/main   # changelog fragments: format, and one per PR (commit first)
python scripts/ci/changelog.py collect --dry-run   # what is unreleased; without --dry-run it writes CHANGELOG.md (release only)
python scripts/ci/license_gate.py             # npm license gate (needs pnpm; installs into a temp dir)
python scripts/ci/third_party.py --write      # regenerate docs/THIRD-PARTY.md after a lockfile change
cargo run -q -p stuffcloud-app -- permissions > docs/api/permissions.md   # after a route or matrix change (a test fails when stale)
STUFFCLOUD_CADDY=/path/to/caddy python3 -m unittest discover -s tests/serving   # the serving layer against a real Caddy (Linux, WSL)
cargo run -q -p stuffcloud-app -- caddyfile > docker/caddy/serving.caddy   # after a change of headers.rs, content_type.rs, site_route.rs or caddy.rs in crates/core/src (a test fails when stale)
cargo run -q -p stuffcloud-app -- openapi > docs/api/openapi.json   # after a handler change, then:
(cd web && pnpm --filter @stuffcloud/api-client generate -- --input ../../../docs/api/openapi.json)
docker compose -f compose.dev.yml up --build  # local dev stack (README, "Local development stack")
python scripts/ci/check_container_hardening.py static   # hardening gate (needs docker for the compose files)
```

Tools: `cargo install --locked cargo-llvm-cov cargo-mutants cargo-deny cargo-fuzz`
(CI pins their versions in the workflows).

Frontend, from `web/` (`corepack enable` once; Node per `.nvmrc`):

```sh
pnpm install --frozen-lockfile
pnpm lint && pnpm typecheck && pnpm test && pnpm build   # coverage floor 95 % per package
pnpm test:mutation                                       # StrykerJS: every mutant of the TypeScript logic must be caught (apps/web: tools + pdf, packages/tools); `pnpm --filter @stuffcloud/tools test:mutation` for one package
pnpm new-tool <id> [--category c] [--sticker s] [--name "N"] [--worker]   # scaffold a tool (ADR 0012)
pnpm check-tools                                         # validate all tool manifests (`vite build` runs the same check)
pnpm perf:build && pnpm check-budgets                    # production build with the Vite manifest, then the gzip budgets of the shell and every tool (docs/PERFORMANCE.md)
CHROME_PATH=... pnpm lighthouse                          # Lighthouse median of 5 runs on that build (needs Chrome or Chromium)
pnpm e2e                                                 # Playwright (Chromium + Firefox) against the built app; once: `pnpm --filter @stuffcloud/web exec playwright install chromium firefox`
CHROME_PATH=... node apps/web/bench/run.ts bench         # animation runtime benchmark (needs Chrome; ADR 0008)
```

## Tests (non-negotiable)

Tests are part of the security design; err on the side of too many (SPEC section 14).

- Every rule gets unit tests on both sides of every boundary, every error variant
  and message is asserted. Coverage floor 95 % lines and regions; never lower it to
  get green.
- Every invariant gets a property test; every parser of untrusted input gets a fuzz
  target that asserts invariants, not just "no panic".
- Every bug and fuzz finding becomes an entry in `tests/regression.rs` and a seed in
  `fuzz/seeds/<target>/`.
- A surviving mutant is a missing test: add the test, do not skip the mutant. This holds for the
  Python CI helpers in `scripts/ci/` too (mutmut, ADR 0007 addendum): an equivalent mutant gets
  `# pragma: no mutate` with the proof next to it, nothing else. And for the TypeScript logic of `web/`
  (StrykerJS, ADR 0007 addendum): an equivalent mutant gets `// Stryker disable next-line <mutator>: <reason>`
  with the proof as the reason; never exclude a file from the scope to get green.
- Never weaken a check (`#[allow]`, `ignore`, lower thresholds, `continue-on-error`)
  to make CI pass; `#[expect(..., reason = "...")]` only where the reason is a proof.

## CI

`ci.yml` job `build` is the required check: an aggregate over fmt, clippy, test (six legs: debug and release, each `db` in two halves (`db-1`, `db-2`) and the other crates),
docs, coverage, mutants (6 shards on the diff of a pull request, 16 on a push to main; round-robin; built with the profile `mutants`, `.cargo/mutants.toml`), mutation-python (mutmut over `scripts/ci/*.py`, gate in `mutation_gate.py`), web-mutants (StrykerJS over the scoped `.ts` files the PR changes, 5 legs: four shares of `apps/web`, split by size, and `packages/tools`; no report of an earlier run; `scripts/ci/test_web_mutants_legs.py` checks that the legs are the whole split), fuzz, web (lint, typecheck, test, build of `web/`), e2e (Playwright +
axe a11y gate, no retries; three parallel legs, `e2e (chromium)`, `e2e (firefox-1)` and `e2e (firefox-2)`, each 20 minutes at most; `scripts/ci/test_e2e_legs.py` checks that they are the whole suite in both browsers), perf-budgets (gzip size of the shell and every tool against `perf-budgets.json` and the manifests' `budget`, `docs/PERFORMANCE.md`), lighthouse (median of 5 runs on the shell: performance, accessibility, best practices >= 95), openapi (committed OpenAPI document and generated TS client match the
handlers), licenses (npm
license gate + THIRD-PARTY.md freshness), dev-stack (container hardening gate on every compose file
and Dockerfile, Caddyfile check, smoke test of the dev stack), authentik (the login against a real authentik, `compose.authentik.yml`), supply-chain, codeql and repo-checks (add new jobs to its `needs`; no job skips itself on changed
paths, because the aggregate counts a skipped job as a failure). `deep-tests.yml` runs nightly: long fuzzing (grows the cached corpus),
full mutants, full mutmut run (with report artifact), the full StrykerJS run (`web-mutants-full`, report artifacts; nightly, on demand too), Miri, 500k proptest cases, fresh advisories, beta toolchain.
Toolchain bump: `rust-toolchain.toml` + `rust-version` in `Cargo.toml` + the `rust:` image in
`docker/app/Dockerfile` (a test enforces it); nightly
bump: `NIGHTLY` in both workflows. Dependabot handles actions, cargo, npm (`/web`,
minor/patch grouped; semver-major `@types/node` is ignored, it follows the Node major in
`web/.nvmrc` and is bumped by hand together with it) and the Docker images (`docker`, `docker-compose`;
every image reference is `name:tag@sha256:digest`) and pip (`/scripts/ci`: mutmut, hash-locked in `requirements-mutmut.txt`
from `requirements-mutmut.in` with `pip-compile --generate-hashes`). A new service in a compose file copies the `x-hardened`
block, a new Dockerfile directory gets a Dependabot entry; the hardening gate fails otherwise.

## Dependencies and licenses

A new dependency must have a GPL-3.0-compatible license. Rust: `cargo deny` (`deny.toml`).
npm: `scripts/ci/license_gate.py` against `scripts/ci/license-policy.toml` (prod and dev,
all platform variants; unknown or missing license fails). The allow list there equals
`deny.toml`'s (a unit test enforces it): add a new license to both, after checking it.
Dev-tooling-only licenses go into `[dev_only]`, odd license fields into `[[exception]]`,
each with a reason. After a lockfile change regenerate `docs/THIRD-PARTY.md` with
`python scripts/ci/third_party.py --write` (CI fails on a stale file). WASM, models, fonts
and data files go into `docs/THIRD-PARTY-ASSETS.md`. CI-only Python tooling (mutmut and what it pulls in,
`scripts/ci/requirements-mutmut.txt`) is in no shipped tree and in neither gate: its licenses are checked by
hand when a pin changes (CONTRIBUTING.md). Details: CONTRIBUTING.md.

## Architecture decisions

Decisions that are expensive to reverse go into `docs/adr/` (index, status values, template
and numbering rule in `docs/adr/README.md`). Do not change an accepted ADR's decision: write a
new one that supersedes it; a gap-filling addendum (SQLite driver, A-01) is appended to the
original. Update the index and `docs/SPEC.md` in the same PR.

## Tools

A tool is a directory `web/apps/web/src/tools/<id>/` created with `pnpm new-tool <id>` (ADR 0012):
`manifest.ts` (schema-checked; a bad one fails `vite build`), `Tool.svelte` (always a `<ToolFrame>`,
which owns the one `<h1>`) and its test. Name, description and keywords are catalogue keys
(`tool.<id>.name|description|keywords`, German and English, in the shell catalogues `src/i18n/messages/`
because the list and the search read them), never literals. Everything else a tool shows is a text of the
tool's own catalogue `src/i18n/tools/<id>.ts` (`en` + `de` + `defineMessages`; `import { t } from` that file in
the tool's files, never the shell `t`): it loads with the tool, not with the shell, so a new tool does not
make the first page load slower (ADR 0011 addendum). What several tools share goes to `src/i18n/shared/`;
never add a tool's text to `messages/en.ts`. A tool never sends file
content anywhere: `fileContent: 'stays-in-browser'`, no network API in tool sources (a test scans
them). Heavy work runs in a worker through `createWorkerPool`/`serveWorker`. New generic pieces
go to kern; the base components come from `@mozra-the-great/kern` (ADR 0014; #121 and its follow-up #202 are done, the last addendum lists what stays local; only the two diff tables are still plain markup) and `src/ui` is gone. A tool gets an e2e spec in `web/apps/web/e2e/specs/` (import `test`
from `../support/fixtures.ts`: it fails the test when the page sends anything but `GET`s of its own
assets (plus the three narrow exemptions of the offline service worker `/sw.js`, ADR 0017, the page's reads of the season setting and of the tool switches, the reads of `/api/v1/settings/legal` and `/api/v1/features` by `/privacy` and `/imprint` (ADR 0044), and the calls of the account pages to the mocked API (fixture `api`, ADR 0028); its own requests are
recorded in Chromium); call `net.watch(file)` so a piece of an uploaded file in any request fails it too, and
`a11y.check(page, '<state>')` after each state: that runs axe).

## Accessibility (gate for every tool and page)

WCAG 2.2 AA is checked on every PR (`docs/ACCESSIBILITY.md`: gate, keyboard map, focus rules, live
regions, motion). `a11y.check` fails the `e2e` job (and so `build`) on any axe violation of the
WCAG A/AA and best-practice rule sets, in Chromium and Firefox, whatever the impact; never switch a
rule off or lower the bar to get green. `pnpm new-tool` creates the spec with the axe check and a
keyboard-only walk (`expectKeyboardOnly` from `e2e/support/keyboard.ts`). A tool or page PR extends it
with `a11y.check` after every state, the keyboard route for each action, a live region for results
that appear, and honours `prefers-reduced-motion`. Reviewers flag a tool PR without its a11y spec.

## API-first (no UI-only features)

stuffcloud must be fully operable without the web UI (SPEC §10, ADR 0010). Flag every
violation in review.

- The web UI talks to the server only through the generated API client; no hand-built API
  calls, no server logic reachable only from the UI.
- A PR that adds or changes a UI action on the instance (user or admin) adds or changes, in
  the same PR, the API endpoint, the CLI command and their tests (API integration test, CLI
  test, UI test). The CLI/OpenAPI parity test must stay green; an exception (only steps that
  need a browser by nature, such as the WebAuthn ceremony or the OIDC redirect) is listed
  in that test with a reason.
- Configurable objects are resources with a natural key: idempotent `PUT` with the full
  writable shape, `GET` returning that shape plus `meta`, `ETag`/`If-Match`, `?dry_run=true`,
  RFC 9457 errors. They also appear in the declarative config (`stuffcloud plan/apply -f`)
  and its JSON Schema.
- Secrets are references to deployment configuration or write-only values (`SecretField`, stored
  encrypted, never returned; ADR 0010 addenda), never values in the declarative file. A new secret
  field is an entry in its resource's `Writable::SECRETS` with its binding fields.
- Authorisation is central (A-07): a new route is added only in `crates/app/src/server.rs`
  (`table`), together with its requirement (`public`, `session` or a permission of the matrix in
  `crates/core/src/policy.rs`); a handler never authorises itself, and a new permission area or
  rule extends the matrix, its tests and `docs/api/permissions.md` in the same PR.

## Changelog

Every PR adds a fragment `changelog.d/<branch with / replaced by ->.md` and does **not** edit
`CHANGELOG.md` (CI fails otherwise): headings `### Added` / `### Changed` / `### Removed` / `### Fixed`
with bullets below, written in English, each naming its issue or PR (`#123`), continuation lines indented by
two spaces. Add it in the same PR, not afterwards. A PR with nothing to record (a pure typo fix) has the
single line `skip: <reason>`; Dependabot is exempt. Never edit a fragment that is already on `main`; a
correction is a new fragment. The release collects the fragments on a branch `chore/release-*` and moves
`[Unreleased]` under the new version heading (CONTRIBUTING.md, "Releasing"); until then `[Unreleased]` in the
file is not complete, `python scripts/ci/changelog.py collect --dry-run` prints it. Rules: `changelog.d/README.md`.

## Design

kern is the design source (ADR 0016, #199). Follow its `code` theme: every colour, font, space and
size in the app is a kern `--k-*` token (`<html data-theme="code">`), and a kern bump alone carries a
theme change into the app. Rules:

- No colour or size literal in a component and no local copy of a kern token. A generic token or
  component the app lacks goes to kern as an issue first (search open and closed ones, never change kern
  from here); until it ships, the app keeps a minimal local `--sc-*` token in `src/styles/theme.css`
  with a "waiting for kern#N" comment, and the contrast and token tests cover it.
- Reusable art (stickers, mascots, season sets, theme texts) belongs in kern (kern#181) and is used from
  there: the SVG files of the mascots, stickers and logo come from `@mozra-the-great/kern/assets/code`
  (a Vite glob over the installed package, never a copy in this repo; `docs/design/` keeps the frozen
  originals only), the panel behind a mascot is `--k-bg-stage`. Only what is truly stuffcloud-only
  stays here: the page layouts, the tool-category to sticker mapping and the app's own copy.
- `docs/design/` (mockups, `stuff.css`, README, `stuffcloud-design-system.pdf`) is a **frozen reference**
  to orient on, not a specification. There is no PDF to rebuild and no CI check on it; do not update it
  after a design change.

## Notes

- Merge gate: ruleset in `.github/rulesets/default.json` (required checks: build,
  workflow-lint, gitleaks, claude-review). CodeQL is the advanced setup
  (`codeql.yml`, called by `ci.yml` as job `codeql`, so `build` covers it); it fails
  on any result. Do not enable the default setup in the repo settings (it blocks the
  uploads). False positives: dismiss in code scanning and exclude the query in
  `.github/codeql/codeql-config.yml` with a reason. Languages: rust, python, actions,
  javascript-typescript.
- Claude review needs the Actions secret `CLAUDE_CODE_OAUTH_TOKEN`; without it the job skips and stays green.

## Instance-neutral (open source)

stuffcloud is open source and must work for any operator. Flag every violation in review.

- No real domain, hostname, IP address, e-mail address or other operator-specific value
  in code, tests, fixtures, default config, docs, ADRs or issue templates. Zones and the
  app address come from admin settings or deployment configuration (SPEC §5), never
  from code.
- Examples and test data use the reserved names from RFC 2606 / RFC 6761
  (`example.com`, `example.org`, `example.net`, `*.example`, `*.test`, `*.invalid`)
  and the documentation IP ranges (`192.0.2.0/24`, `198.51.100.0/24`,
  `203.0.113.0/24`, `2001:db8::/32`).
- CI enforces it: `scripts/ci/check_operator_domains.py` searches every tracked file for the
  domains and e-mail addresses of the maintainer's list (Actions secret/variable
  `STUFFCLOUD_FORBIDDEN_DOMAINS`, not in the repo; an entry with `@` is one exact address; pull
  requests without access to it get a notice and a reduced check). Never write a real domain or
  address into a test or doc to "test" it: use a reserved name.
- The only allowed project-specific URLs are the project's own links (repository,
  issue tracker, licence, release/update source) — and only where they are needed.

---

## Working rules

These rules apply regardless of what's above. They mirror the operator's global
Claude Code configuration so this repo behaves consistently even if opened on a
different machine or by a collaborator.

### Language

- Chat responses: German
- Everything that goes into the repo — code, comments, commit messages, branch
  names, PR descriptions, CHANGELOG: English (default, more compact)
- Respect a project's already-established language convention if one exists

### Approach — get it right once instead of fixing it ten times

1. Fully understand the task before starting
2. Think through the solution: edge cases, error handling, dependencies, blast radius
3. Only then implement it completely and correctly

No placeholders. No `// TODO` without a resolution attached. No half-finished
implementations.

For larger tasks: use Plan Mode before writing code. If something is fundamentally
unclear and would change the direction of the solution, ask once rather than
building in the wrong direction.

### Coding rules

- TypeScript: no `any`, explicit types
- Conventional Commits: `feat:`, `fix:`, `chore:`, `docs:`, `refactor:`, `test:`
- Follow the project's existing conventions over these defaults when they conflict

### Git workflow

- Never commit directly to `main`/`master` — always a feature branch
- Branch names in English, kebab-case (`feat/...`, `fix/...`)
- Before every push: check `git status` and `git diff --staged`
- No `git push --force` on main/master

### Security

- `.env`, `.env.*`, `*.pem`, `*.key`, `*.secret` — never read, log, or commit
- No credentials/tokens/passwords in code
- Secrets via environment variables or a secrets manager, never in plaintext

### Subagents — delegate proactively

Use these specialists without being asked each time, as soon as the situation fits:

- **test-runner** → right after writing or changing application code
- **security-reviewer** → after auth/input/dependency changes, and before any release
- **code-reviewer** → before a merge / after finishing a feature
- **debugger** → as soon as a test fails, a stack trace shows up, or behavior is unexpected

Run independent analyses (e.g. security + tests) in parallel. Skip subagents for
trivial changes — the overhead isn't worth it.
