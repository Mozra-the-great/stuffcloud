# Containers, CI and the root

## Files in the root

- `.cargo/mutants.toml`: how `cargo mutants` builds
- `.env.example`: the variables of the local dev stack
- `Cargo.toml`: workspace, lint set, release profile (overflow checks on)
- `compose.authentik.yml`: the login against a real authentik (app, authentik, its database, a proxy; no way out,
  secrets made for the run); driven by `scripts/ci/authentik_login.py` (`docs/OIDC.md`)
- `compose.dev.yml`: local dev stack (Caddy, app, Mailpit, `connector` in the place of the tunnel connector, ADR 0051;
  `edge` as a user of its own)
- `deny.toml`: cargo-deny: advisories, GPL-compatible licenses, sources
- `pyproject.toml`: mutmut and coverage of the CI helpers
- `rust-toolchain.toml`: pinned stable (same as rust-version in `Cargo.toml`)

## `docker/`

- `app/bootstrap.dev.json`: bootstrap of the dev stack (reserved names, open sign-up, `smtp` group for Mailpit)
- `app/Dockerfile`: distroless, non-root
- `app/zone.dev.json`: the zone for sites that somebody makes in the dev stack (README)
- `authentik/`: blueprints, `Caddyfile`, `bootstrap.json` of `compose.authentik.yml`
- `caddy/Caddyfile.dev`: the Caddy of the dev stack
- `caddy/Dockerfile`: web build baked in
- `caddy/serving.caddy`: generated: what Caddy serves and with which headers, ADR 0049
- `caddy/sites/`: three made-up sites
- `edge/Dockerfile`: distroless, non-root, writes only empty marks into `STUFFCLOUD_EDGE_MARKS_DIR` and reports into
  `STUFFCLOUD_EDGE_REPORTS_DIR`, and has no directory for them in the image; ADR 0060, ADR 0074, ADR 0082

## `.github/` and `.claude/`

- `.claude/agents/`: the roles of the CI review
- `.github/` besides the workflows: rulesets, templates, Dependabot, CodeQL configuration, `labels.json`
- `.github/workflows/ci.yml`: ci, the required check
- `.github/workflows/claude-code-review.yml`: claude review
- `.github/workflows/claude.yml`: answers a mention of Claude in issues and PRs
- `.github/workflows/codeql.yml`: CodeQL, called by `ci.yml`
- `.github/workflows/deep-tests.yml`: deep-tests, nightly
- `.github/workflows/labels.yml`: applies `labels.json`, opt-in
- `.github/workflows/secret-scan.yml`: secret-scan
- `.github/workflows/workflow-lint.yml`: workflow-lint

## `scripts/ci/`

- `authentik_login.py`: login through a real authentik
- `changelog.py`: changelog fragments: check + collect
- `check_container_hardening.py`: container hardening gate
- `check_cookies.py`: cookie scope gate: Rust, `Cargo.toml`, Caddyfiles, `web/`
- `check_crypto.py`: crypto misuse gate: reviewed call sites of salts, literal keys, SHA-2; SHA-1 only for the HMAC of
  TOTP; no MD5
- `check_edge_dependencies.py`: which crates may be in `edge`; ADR 0060
- `check_operator_domains.py`: operator-domain gate: domains and e-mail addresses from the Actions secret/variable
  `STUFFCLOUD_FORBIDDEN_DOMAINS`, reduced check without it
- `dev_stack_smoke.py`: dev stack smoke test
- `job_times.py`: warns about the jobs of the nightly run that needed more than 80 % of their time limit; ADR 0007
- `labels.py`: label script (opt-in via `LABELS_ENABLED`)
- `license-policy.toml`: the policy of `license_gate.py`
- `license_gate.py`: npm license gate; `license_policy.py`, `npm_licenses.py` and `spdx.py` are its parts
- `mutation_gate.py`: mutation gate: mutmut over these scripts, config in the root `pyproject.toml`
- `requirements-mutmut.txt`, `requirements-mutmut.in`: the pinned mutmut
- `test_*.py`: tests of the helpers, and checks of workflows, compose files and `docs/structure/`
- `third_party.py`: `THIRD-PARTY.md` generator
- `web_mutation_gate.py`: mutation gate of `web/`: reads the report of StrykerJS and fails on what its score leaves out;
  ADR 0007

## `tests/serving/`

Headers, content types and isolation of the serving layer against a real Caddy (Python, job `dev-stack`).

- `attack_site/`: the site of a text that is full of attacks, written by `crates/text/tests/attack_suite.rs`
- `browser_stack.py`: the same Caddy over TLS for `web/apps/web/e2e/serving/`
- `edge.py`: the real `edge`, with a file of its own or the one of the real app
- `harness.py`: the Caddy, made-up sites, stubs for `edge` and `app`
- `hosting.py`: the real app on the directories of that Caddy, and people who use it
- `password-hash.txt`: the password of `test_edge.py`, hashed; a test in `crates/edge` compares it
- `test_edge.py`: sites with a password behind the real Caddy and the real `edge`
- `test_hosting.py`: the life of a site with the real app and the real Caddy, up to the deletion of the account
- `test_reports.py`: a report about a site, from the visitor to the block, with the real app, `edge` and Caddy; ADR 0082
- `test_serving.py`: the tests
- `test_site_passwords.py`: the password of a site with the real app, `edge` and Caddy; ADR 0063
- `test_slow_clients.py`: half requests by the hundred, with the real app behind the real Caddy; ADR 0070
- `test_texts_once.py`: texts that can be read once with the real app, `edge` and Caddy; ADR 0074

## `fuzz/`

cargo-fuzz, own workspace, nightly.

- `dicts/`: dictionary
- `fuzz_targets/`: targets
- `seeds/<target>/`: seeds
