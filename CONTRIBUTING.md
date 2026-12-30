# Contributing

This is primarily a personal/solo-maintained project. If you're proposing a
change:

## Workflow

1. Never commit directly to `main` — create a feature branch.
2. Branch names: English, kebab-case, prefixed by type — `feat/...`,
   `fix/...`, `chore/...`, `docs/...`, `refactor/...`, `test/...`.
3. Commits follow [Conventional Commits](https://www.conventionalcommits.org/):
   `feat:`, `fix:`, `chore:`, `docs:`, `refactor:`, `test:`.
4. Design change? kern is the design source (ADR 0016): follow its `code` theme and its `--k-*`
   tokens. A token or component stuffcloud lacks goes to kern as an issue first. `docs/design/`
   is a frozen reference, nothing there has to be kept in step.
5. Add a changelog fragment `changelog.d/<branch>.md` (`/` in the branch name becomes `-`; English,
   with the issue or PR number) and leave `CHANGELOG.md` alone: see
   [`changelog.d/README.md`](changelog.d/README.md).
   A decision that is expensive to reverse (stack, hosting model, storage, auth, public
   surface, test strategy) also gets an architecture decision record, see
   [Architecture decisions](#architecture-decisions).
6. Open a pull request against `main`. CI (and, where configured, Claude Code
   review) must pass before merge.
7. No `git push --force` on `main`.

## CI

Every PR runs the checks below (none has a `paths:` filter, so they run on
docs-only PRs too):

| Check | What it does |
|---|---|
| `build` | Aggregate of every job in `.github/workflows/ci.yml`: rustfmt, clippy (warnings are errors), unit/property/regression/doc tests, rustdoc, coverage (95 % floor), mutation testing of the changed lines, mutation testing of the Python CI helpers (`mutation-python`), mutation testing of the TypeScript logic of the files a PR changes (`web-mutants`), 2-minute fuzz run per target, frontend (`web/`: lint, svelte-check/tsc, Vitest with 95 % coverage floor, production build, frozen lockfile), npm license gate and `THIRD-PARTY.md` freshness, `cargo-deny`, CodeQL (`security-extended`, fails on any result), label-script tests, changelog fragments (`scripts/ci/changelog.py`) |
| `workflow-lint` | actionlint + zizmor over the workflows and `dependabot.yml` |
| `gitleaks` | Secret scan over the PR range, using `.gitleaks.toml` |
| `claude-review` | Optional Claude Code review; needs the `CLAUDE_CODE_OAUTH_TOKEN` secret and is **skipped (green)** without it |

`deep-tests.yml` runs nightly and on demand (not required): long fuzzing, the
full mutation run (Rust, the Python CI helpers and the TypeScript logic of `web/`), Miri, 500 000 property-test cases, fresh
advisories and the beta toolchain. Treat a red run like a red PR.

- **A red night opens an issue:** the job `report` opens "Deep tests: the nightly run is red" with the
  jobs that did not pass and the run. Later red nights update its text without a comment, the next
  green night closes it. A run by hand changes nothing there.
- **Miri** runs `crates/core` in parallel legs, one per group of test binaries. A new file in
  `crates/core/tests/` goes into a leg of the job `miri`; `scripts/ci/test_deep_tests.py` fails (in
  `repo-checks`) when a file is in no leg or in two, and when a job is missing in the `needs` of `report`.

### Tests

Tests are part of the security design (`docs/SPEC.md`, section 14). A change to
Rust code comes with unit tests for both sides of every boundary; a new
invariant with a property test; a new parser of untrusted input with a fuzz
target; a fixed bug with an entry in `tests/regression.rs` and a seed in
`fuzz/seeds/`. Never lower a threshold or skip a check to get green.

**Rust tests on a slow disk:** each commit of a database waits for the disk (ADR 0001, `synchronous = FULL`), and the tests make
thousands of databases. On Linux `TMPDIR=/dev/shm cargo test ...` keeps them in memory, as CI does. A directory `/tmp` in memory does the same.

**Rust on Windows** needs a complete toolchain, because SQLite and `ring` compile C and assembly: the MSVC
target with the C++ build tools of Visual Studio, or the GNU target with MinGW-w64 (`gcc`, `ar` and `dlltool` in
`PATH`). Without one, use WSL. A replacement for these tools may satisfy the linker and still give a program that dies
with an access violation (a "segmentation fault" in Git Bash) before `main`, whatever the command (#427). So if
`stuffcloud-app openapi` crashes, try `stuffcloud-app version` first: when that crashes too, it is the build.

### Mutation testing of the Python CI helpers

The helpers in `scripts/ci/` are security gates whose only visible output is "pass", so the
rule of the Rust code holds for them too (ADR 0007, addendum): a surviving mutant is a
missing test. [mutmut](https://github.com/boxed/mutmut) 3 changes every function of
`scripts/ci/*.py` one small step at a time (an inverted comparison, a `return None`, a changed
string or number) and reruns the tests that call it; a mutant that no test notices fails the
check. `mutmut run` itself always exits 0, so `scripts/ci/mutation_gate.py` reads its summary
and fails on a survivor, on a mutant without any test, and on an empty run.

- **CI:** job `mutation-python` in `ci.yml` (part of `build`) runs the whole directory when a PR
  touches `scripts/ci/` or `pyproject.toml`, and on every push to `main`; the job never skips
  itself, on any other PR its steps pass with nothing to do. `deep-tests.yml` runs it
  every night and keeps the report (`mutmut-report`: summary, list of survivors with their diffs,
  the per-file results) as an artifact. The full run is 4 561 mutants: 10 minutes with four
  processes on a busy development computer (2026-12-23); a hosted runner needed 22 to 35 with the two tests named below. About 45 mutants are endless loops that end at mutmut's time limit
  and count as caught. The limit is 15 times the time of the tests that reach the mutant, so the two tests that
  scan the whole repository are left out of this run (`pyproject.toml`) and a new slow test makes it longer
  than it looks (ADR 0007, addendum). `ulimit -v` keeps a loop that fills a list from using up the memory of the runner. That is why the PR job runs only when the helpers changed, and always the whole directory.
- **Locally** (mutmut needs `fork`: Linux, macOS or WSL, not native Windows):
  `python -m pip install --require-hashes --no-deps -r scripts/ci/requirements-mutmut.txt`, then
  `mutmut run && mutmut export-cicd-stats && python scripts/ci/mutation_gate.py` from the repository
  root. `mutmut results` lists what survived, `mutmut show <name>` shows the change. mutmut reruns only
  functions whose source changed, so a second run after a fix is fast. The `mutants/` directory is a
  copy of the tree (ignored by git).
- **A survivor is fixed with a test**, never by skipping it. Only a mutant that provably cannot change
  behaviour gets `# pragma: no mutate` on its line (or `# pragma: no mutate block` on a `def`), and the
  comment says why it is equivalent.
- **Scope:** every `scripts/ci/*.py` except the tests and `conftest.py`. `dev_stack_smoke.py` drives a
  running Docker stack and is not mutated (the CI job `dev-stack` runs it for real; importing it also
  patches `socket.getaddrinfo`), and so is `authentik_login.py` (CI job `authentik`). `check_container_hardening.py` is mutated completely: its Docker calls
  all go through `run`, which the tests replace by a recorder, so no Docker is needed.
- **Layout:** the helpers find the repository from their own location, so `pyproject.toml`
  (`[tool.mutmut]`) copies the files the tests read into `mutants/` (`also_copy`). A new helper or a
  test that reads another part of the repository adds it there. The helpers and their tests import each
  other by plain file name, mutmut names mutants after the path (`scripts.ci.check_cookies`), so
  `scripts/ci/conftest.py` (pytest only, not used by `unittest`) registers every helper under both names.
- **Windows:** mutmut does not run natively on Windows (it needs `fork`). The unit tests, the mutation
  gate and the coverage run do; for the mutation run use WSL or let CI do it.
- **mutmut itself** is CI tooling: pinned with hashes (`requirements-mutmut.txt`, generated from
  `requirements-mutmut.in` with `pip-compile --generate-hashes`, installed with `--require-hashes`) and
  updated by Dependabot (`pip`, `/scripts/ci`). Nothing of it is shipped and the helpers stay
  standard-library only. It is in neither license gate (they read `Cargo.lock` and the pnpm lockfile),
  so no policy file changes; the licenses are checked by hand when a pin changes. Checked for the
  current pins (PyPI metadata): BSD-3-Clause (mutmut, click, setproctitle), BSD-2-Clause (pygments, colorama),
  MIT (pytest, rich, textual, libcst, pluggy, pyyaml, markdown-it-py and its plugins, ...),
  Apache-2.0 (coverage), Apache-2.0 OR BSD-2-Clause (packaging) and PSF-2.0 (typing-extensions, and the
  parts of libcst derived from the standard library); all are GPL-3.0-compatible and tooling only. Look at
  the licenses of every package a Dependabot PR adds before merging.
- `coverage.py` (installed with mutmut) measures the line and branch coverage of the helpers in the
  same job (floor in `ci.yml`), which shows untested branches before the mutation run starts.

### Mutation testing of the Rust code

`cargo mutants --workspace --all-features` changes the code and expects a test to fail for every change. A pull
request tests the changed lines (6 shards), the nightly run everything (48 shards), and a push to `main` nothing (ADR 0007).
`.cargo/mutants.toml` selects the profile `mutants` of the root `Cargo.toml`: the test profile, built
incrementally, without debug data and with optimised dependencies. Rebuilding was two thirds of the
time: measured on 2026-12-23, the same shard of 216 mutants took 24 minutes instead of 51 with the same result for
every mutant. `CARGO_INCREMENTAL=0` in the environment wins over the profile, so set it to 1 (CI does).

### Mutation testing of the TypeScript logic

The rule of the Rust code holds for the logic in `web/` too (ADR 0007, addendum): a surviving
mutant is a missing test. Coverage shows that a line ran, not that a wrong line would be
noticed, and a flipped comparison in the subnet calculator or a sanitiser branch no test asserts on
passes the 95 % floor. [StrykerJS](https://stryker-mutator.io/) 10 (Apache-2.0) changes the code one
small step at a time (an inverted comparison, a removed statement, a changed string or number) and
reruns the Vitest tests that cover that line; a mutant that no test notices fails the check.

- **Scope:** the `.ts` files of `web/apps/web/src/tools/<id>/`, `web/apps/web/src/pdf/`, `web/apps/web/src/images/`, `web/apps/web/src/wasm/` and `web/apps/web/src/account/`, and of
  `web/packages/tools/src/`, without tests, the `manifest.ts` of each tool (static data that the manifest schema, which is
  mutated, and `pnpm check-tools` check) and `.d.ts` files. The scope and its exclusions, each with its reason,
  are in `web/apps/web/stryker.config.mjs`, `web/packages/tools/stryker.config.mjs` and
  `web/stryker.shared.mjs`. Not in scope for now: `packages/api-client` (generated), `src/i18n/messages`,
  `src/i18n/tools` and `src/i18n/shared` (catalogues, string literals only), `src/styles` (base CSS and the app-local `--sc-*` tokens; the tokens are kern's) and the `.svelte` components (they
  mostly render, and the e2e specs with axe cover them); the components are worth another look once the
  logic is clean.
- **Locally**, from `web/`: `pnpm test:mutation` runs both packages, `pnpm --filter @stuffcloud/tools test:mutation`
  one. A single file: `pnpm exec stryker run --mutate src/tools/subnet/net.ts` in the package directory.
  `STRYKER_CHANGED_FILES_FILE=<list>` restricts a run to the listed files (paths relative to `web/`, one per
  line) and `STRYKER_SHARD=<index>/<count>` to one share of the scope (or of the listed files), split by file size; the HTML
  report is `reports/mutation/mutation.html`. While a survivor is being killed,
  `STRYKER_TESTS="tests/tools/subnet*.test.ts"` runs only those test files (seconds instead of minutes for the
  initial run); the final check runs them all. Stryker instruments the files in place (the tests read
  files outside their package) and puts them back at the end; do not edit sources while it runs.
- **CI:** the job `web-mutants` in `ci.yml` (part of `build`) mutates the scoped files
  the PR changes, in four legs for `apps/web`, split by file size, and one for `packages/tools`. It uses no
  report of an earlier run (`--incremental`), because such a report can hide a survivor (ADR 0007). It never skips
  itself: a leg without a file runs its steps and passes with nothing to do.
  `thresholds.break: 100` fails the job on any survivor and on a mutant that no test covers. After it,
  `scripts/ci/web_mutation_gate.py` reads the report and fails on what that score leaves out: a `RuntimeError` (see below), a mutant
  that was not tested, a status it does not know, no report, and, in the nightly run, a report without any mutant. The full run of every file is the job `web-mutants-full` in `deep-tests.yml`
  (8 shards of `apps/web` and one of `packages/tools`, sharded by file size, HTML and JSON reports as
  artifacts). It runs nightly (and on demand): the last survivor of the progress list in #162 is closed, so a
  red night means a mutant that a changed test or helper let live; treat it like a red PR.
- **A survivor is fixed with a test**, never by excluding the file or lowering the threshold: assert both
  sides of the boundary, the exact message, the value that was lost. Only a mutant that provably cannot
  change behaviour gets `// Stryker disable next-line <mutator>: <reason>`, with the proof as the reason.
  Where a small change of the code removes the equivalent mutant (a type guard that is exactly
  `Number.isFinite` instead of a `typeof` check next to it), change the code instead.
- **Timing tests:** the instrumented code is several times slower, so a test that bounds its run time
  writes the limit as `timeBudget(ms)` (`tests/time-budget.ts`); `vitest.stryker.config.ts` multiplies it
  under Stryker and leaves it alone everywhere else. A mutant that makes a run endless ends at the time
  limit of Stryker (`timeoutMS`) and counts as caught, like with `cargo mutants`.
- **Code that runs while a file loads:** a mutant in it is *static*. Stryker then runs the whole suite for it,
  with the time limit of the whole suite, until one test fails. `web/stryker.sequencer.ts` puts the test files that import the
  mutated file first, so a test that notices the mutant should import the file itself and not only a page that uses it: with
  the order of Vitest `groups.ts` took 41 minutes for 164 such mutants (#563). So call the code under test inside `it`, not in the body of `describe` or
  at the top of a test file: one such call made `json.ts` take 53 minutes (#381).
- **`RuntimeError`:** the mutant kept the test runner from working, and no test failed. There are two usual causes. An error while
  a module loads stops every test file that imports it before its first test: load that module within a test, as
  `web/apps/web/tests/modules-load.test.ts` does. An error in a promise that nobody waits for belongs to no test: await
  the promise in a test. A loop that fills the memory ends this way too: change the code so that the mutant cannot stand still (#551).
- **Stryker itself** is a `devDependency` of both packages (`@stryker-mutator/core`, `vitest-runner`),
  in the lockfile and the npm license gate like every other dev tool. It brings in `caniuse-lite`
  (CC-BY-4.0, browser support data, never shipped), which is in `[dev_only]` of
  `scripts/ci/license-policy.toml` with that reason. `docs/THIRD-PARTY.md` lists runtime dependencies
  only and does not change.

### Operator-domain check (maintainers)

stuffcloud is instance-neutral (CLAUDE.md): no real domain of any operator may appear in a
tracked file. `scripts/ci/check_operator_domains.py` (step "No operator domain in tracked
files" of `repo-checks`, part of `build`) searches every tracked file and file name for the
domains and e-mail addresses of a list that is **not in the repository**. The list is read from the environment
variable `STUFFCLOUD_FORBIDDEN_DOMAINS`, which the workflow fills from the repository's Actions
secret of the same name (preferred) or, if there is no secret, from the Actions variable of
the same name.

Setting it (repository admin, once; **Settings > Secrets and variables > Actions**):

1. Tab **Secrets**, **New repository secret** (preferred; a secret is masked in logs and is not
   passed to pull requests from forks). Name: `STUFFCLOUD_FORBIDDEN_DOMAINS`.
   Alternatively tab **Variables**, **New repository variable**, same name; note that a
   variable is plain text and may be readable by workflows of fork pull requests, so use it
   only for names that may become known.
2. Value: the registrable domains and e-mail addresses to keep out, one per line or separated
   by commas, in the format `one.example, two.example, someone@mail.example` (placeholders:
   reserved names are ignored, so enter the real ones). `#` starts a comment.
   - **Domain entry** (no `@`): a leading `*.` is ignored, subdomains are covered
     automatically, matching is case-insensitive, an internationalised name is matched in its
     Unicode and its Punycode form.
   - **E-mail entry** (contains `@`): exactly one address, `local@domain`, with a dot in the
     domain. It protects that one mailbox without forbidding its provider: `someone@mail.example`
     does not make `mail.example`, `other@mail.example` or `www.mail.example` a violation.
     Matching is case-insensitive and on whole addresses only: `xsomeone@mail.example`,
     `first.someone@mail.example` and `someone@mail.example.org` are not hits. Also found: the `@`
     written as `%40`, `&#64;`, `&#x40;`, `&commat;` or `\u0040`, an address after a `%XX` escape
     (`a%20someone@mail.example`), and an address in a file name. Not found: `someone [at]
     mail.example`, split or reversed text, base64 or quoted-printable, a double-encoded `%2540`,
     and an address directly followed by a file extension in a file name
     (`someone@mail.example.json`, which looks like a longer domain). The local part is ASCII
     (letters, digits and ``! $ % & ' + / = ? ^ _ ` { | } ~ . -``, at most 64 characters, no
     leading, trailing or doubled dot; `#`, `*`, `,` and `;` are not allowed), the domain part
     may be internationalised. Enter the bare address, without a display name or `<...>`.
   - Names reserved for documentation (`example.com`, `example.org`, `example.net`,
     `*.example`, `*.test`, `*.invalid`, `*.localhost`) are always allowed and ignored if
     listed, as a domain or as the domain part of an address.
3. A malformed entry (neither a valid domain nor a valid address) fails the check (exit code 2)
   with the number of the entry, never its text. A finding prints `path:line: forbidden domain
   (entry N)`, for an e-mail entry `path:line: forbidden e-mail address (entry N)`: the listed
   domain or address and the offending line are never printed, because the logs of a public
   repository are public.

Without the secret or variable, or for pull requests that do not receive it (forks,
Dependabot), the step prints a notice and passes: a **reduced check**, nothing was searched
for. Own pull requests get the full check. Run it locally with the same variable:
`STUFFCLOUD_FORBIDDEN_DOMAINS=... python scripts/ci/check_operator_domains.py`. Its tests use
only reserved names (`*.example` placeholders, also for the addresses) (`python -m unittest discover -s scripts/ci -p "test_*.py"`).

### Frontend (`web/`)

The frontend is a pnpm workspace that only needs Node and pnpm; the Rust workspace
and its CI jobs do not depend on them. Use the Node version in `web/.nvmrc`
(`engine-strict` is on) and run `corepack enable` once, so pnpm matches the
`packageManager` field. From `web/`:

```sh
pnpm install --frozen-lockfile   # the lockfile is committed
pnpm lint        # ESLint (type-aware, `any` is an error) + Prettier --check
pnpm typecheck   # tsc / svelte-check
pnpm test        # Vitest; coverage floor 95 % in every package, never lower it
pnpm build       # Vite production build + package emit checks
pnpm format      # Prettier --write
```

A new tool starts with `pnpm new-tool <id>` (manifest, page, test, the three German and English texts of the list in
`src/i18n/messages/`, and an empty `src/i18n/tools/<id>.ts` for the texts of the tool's own page; `--worker` adds the
worker setup); `pnpm check-tools` validates every manifest and `pnpm build` fails on a bad one (ADR 0012). The tool's own
texts go into its catalogue (English first, the German ones with the same keys: the compiler and
`tests/i18n-catalogs.test.ts` fail on a missing, an extra or an unused key) and the tool's files read them with
`import { t } from '../../i18n/tools/<id>.ts'`; the catalogue loads with the tool, so a text there costs the tool's
budget, not the shell's, and the first page load stays as fast as it was (ADR 0011 addendum, `docs/PERFORMANCE.md`).
Never add a tool's text to `src/i18n/messages/en.ts`. Its id also goes into `TOOL_IDS` in
`crates/core/src/tool_switches.rs`, so that an admin can switch the tool off (ADR 0038); regenerate the OpenAPI document and
the client afterwards.

Size budgets (T-25): `pnpm perf:build && pnpm check-budgets` builds the app with the Vite manifest and checks the
gzip size of the shell and of every tool against `web/apps/web/perf-budgets.json` and the `budget` of each manifest
(CI job `perf-budgets`); `pnpm lighthouse` (with `CHROME_PATH` set) runs the Lighthouse gate on that build (CI job
`lighthouse`, performance, accessibility and best practices at least 95). A new tool sets its `budget` to the measured
size plus 15 %; a bigger budget is a reviewed change with the reason in the PR. Numbers and rules:
[`docs/PERFORMANCE.md`](docs/PERFORMANCE.md).

Browser tests: `pnpm e2e` runs Playwright in Chromium and Firefox against the built app (once:
`pnpm --filter @stuffcloud/web exec playwright install chromium firefox`; details in
`web/apps/web/e2e/README.md`). Accessibility is checked on every PR: each e2e state calls
`a11y.check(page, '<state>')` (axe, WCAG 2.2 AA, zero violations), and every tool brings a spec that
also walks it with the keyboard alone (`pnpm new-tool` creates it). The gate, the keyboard map and
the focus and live-region rules are in [`docs/ACCESSIBILITY.md`](docs/ACCESSIBILITY.md); the
reduced-motion test needs no work from a tool as long as it does not animate on its own.

Layout: `apps/web` (Svelte + Vite single-page app), `packages/tools` (manifest schema, worker pool),
`packages/api-client` (typed client; `pnpm --filter @stuffcloud/api-client generate
-- --input <openapi.json>` writes `src/generated/schema.d.ts` once `app` exports its
OpenAPI document). All settings come from `tsconfig.base.json` (`strict`,
`noUncheckedIndexedAccess`, `exactOptionalPropertyTypes`) and `eslint.config.js`.
The frontend jobs are part of `build`; run the commands above before opening a PR.

### Adding a dependency (license rules)

Every dependency needs a GPL-3.0-compatible license (`docs/SPEC.md`, section 3); two
CI gates enforce it and both run on every PR as part of `build`:

- **Rust:** `cargo deny check` (job `supply-chain`, `deny.toml`). A license that is not
  in `[licenses].allow` fails; exceptions are per crate, with a reason.
- **npm (`web/`):** `python3 scripts/ci/license_gate.py` (job `licenses`). It checks
  every package of the pnpm workspace, production and dev, including the native packages
  of other platforms, against `scripts/ci/license-policy.toml`. An unknown, missing or
  unlisted license fails.
  - The allow list there is the same list as in `deny.toml`; a unit test fails when they
    differ. Allowing a new license means: check that it is GPLv3-compatible, then add it
    to **both** files in the PR and say why in the PR description.
  - A license that is fine for tooling but not for shipped code (it is not in a
    production dependency tree) goes into `[dev_only]` with a reason.
  - A package with a missing or non-SPDX license field gets an `[[exception]]` (name and
    exact license text, with a reason) after you read its license file. It stops matching
    when the text changes.
- **`docs/THIRD-PARTY.md`** lists every runtime dependency with version, license and
  source. It is generated; after changing a lockfile run
  `python3 scripts/ci/third_party.py --write` (needs `cargo` and `pnpm`) and commit the
  result, or the `licenses` job fails with the diff.
- WASM modules, ML models, fonts and data files are in neither tree: add a row to
  `docs/THIRD-PARTY-ASSETS.md` in the same PR.

Run the tooling tests with `python3 -m unittest discover -s scripts/ci -p "test_*.py"`
(Python 3.11 or newer).

Workflow rules: actions are pinned by full commit SHA with a `# vX.Y.Z` comment,
event data (`github.event.*`, branch names, titles) goes through `env:` and
never into `run:` via `${{ }}`, and `permissions:` stays minimal. Run
`actionlint` and `zizmor` locally before pushing a workflow change; the setup
steps, costs and the open runner/ruleset decisions are in
[`docs/TEMPLATE-SETUP.md`](docs/TEMPLATE-SETUP.md).

## Releasing

The changelog part of a release, on a branch `chore/release-<version>` (only `chore/release-*` and
`chore/changelog-*` may edit `CHANGELOG.md`):

1. `python scripts/ci/changelog.py collect --dry-run` prints `[Unreleased]` with all fragments in it.
2. `python scripts/ci/changelog.py collect` writes it to `CHANGELOG.md` and deletes the fragments.
3. Edit the section where needed, then put the heading `## [X.Y.Z] - YYYY-MM-DD` under
   `## [Unreleased]`, so that everything collected belongs to the version and `[Unreleased]` is empty.
4. Commit both and open the pull request. If another one is merged meanwhile, merge `main` and
   run `collect` again: its entries land under `[Unreleased]`. Move them if they belong to the release.

## Architecture decisions

Decisions that are expensive to reverse are written down as ADRs in
[`docs/adr/`](docs/adr/README.md): context, decision, consequences and alternatives
considered. Read the index before changing the stack, the hosting or auth model, storage, the
public surface or the test strategy. To add one, copy the template in
[`docs/adr/README.md`](docs/adr/README.md), take the next free number, add it to the index and
update `docs/SPEC.md` in the same PR if the decision changes what the SPEC says. Do not edit an
accepted ADR to change its decision: write a new one that supersedes it (an addendum that
only fills a gap, such as the SQLite driver in ADR 0001, is added to the original).

## Reporting bugs / requesting features

Use the issue templates under `.github/ISSUE_TEMPLATE/`.

## Security issues

Do not open a public issue — see [`SECURITY.md`](SECURITY.md).
