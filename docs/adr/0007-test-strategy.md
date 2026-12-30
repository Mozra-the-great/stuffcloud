# ADR 0007: Test strategy: err on the side of too many tests

- Status: Accepted (Python CI helpers and the TypeScript logic of web/ under the mutation rule: see the addenda "Python CI helpers" and "TypeScript logic of web/")
- Date: 2026-11-14 (SPEC draft 0.3, section 14 rewritten)
- Decided in: [SPEC 14](../SPEC.md#14-quality-ci-and-testing), [PR #101](https://github.com/Mozra-the-great/stuffcloud/pull/101), `CLAUDE.md` ("Tests (non-negotiable)")

## Context

stuffcloud hosts untrusted content on an exposed instance, and the security of the whole
system rests on a few rules: which paths and names are accepted, who may do what, which
headers a site gets. Rust prevents memory errors but not logic errors in exactly these rules
([SPEC 4](../SPEC.md#4-architecture-overview), "Stack rationale"). The project is
solo-maintained (CONTRIBUTING.md), so the safety net has to be automatic and strict from the
first line of code, not added later.

## Decision

Tests are part of the security design. The pipeline is built before the code that needs it
most (SPEC 15, phase 1) and is run more than seems necessary.

1. **Required checks** (ruleset): `build`, `workflow-lint`, `gitleaks`, `claude-review`.
   `build` is an aggregate job in `ci.yml` that is green only when every job of the workflow
   succeeded (a skipped or cancelled job counts as a failure), so new jobs join its `needs`
   and never the ruleset. No job has a path filter. CodeQL runs as one of those jobs.
2. **Per PR and push:** `fmt`, `clippy` (pedantic set, every warning an error), `test`
   (unit, property with 4096 cases, regression and doc tests, debug and release, `--locked`),
   `docs`, `coverage` (at least 95 % of lines and of regions), `mutants` (on the changed
   lines; a surviving mutant fails), `fuzz` (every target for 2 minutes with AddressSanitizer),
   `codeql`, `supply-chain` (`cargo-deny`), the frontend jobs (`web`, `licenses`) and
   `repo-checks`.
3. **Nightly** (`deep-tests.yml`, not required, failures handled like a red PR): 45 minutes of
   fuzzing per target with a growing corpus, the full mutation run, Miri, 500 000 property
   cases, fresh advisories, the beta toolchain.
4. **Test layers:** unit tests on both sides of every boundary with every error variant and
   message asserted; property tests for every invariant; a regression corpus where every bug
   and fuzz finding becomes an entry plus a fuzz seed; fuzz targets for every parser of
   untrusted input that assert invariants, not only "does not panic"; mutation testing;
   API integration tests for every route against every role; edge tests; archive tests;
   frontend unit, Playwright and axe tests, plus a test that no tool sends file content;
   container checks. Which layers apply from which phase is stated in SPEC 14.
5. **A check is never weakened to make a PR green:** no `#[allow]`, `ignore`, lowered
   threshold or `continue-on-error`; `#[expect(..., reason = "...")]` only where the reason
   is a proof. A lowered threshold needs a reason in the PR. A surviving mutant is a missing
   test.

## Consequences

- Positive: rules that protect the system (paths, subdomains, later archive entries, headers,
  permissions) are specified by tests on both sides of every boundary, not by reading code;
  regressions of fixed attacks cannot come back unnoticed.
- Positive: mutation testing shows when tests execute lines without checking behaviour; the
  coverage floor alone cannot show this.
- Negative: slower and more expensive PRs (mutation, fuzzing, ASan runs) and a nightly job
  that needs attention.
- Negative: contributors, human or AI, spend a large part of each change on tests, and
  every new crate or parser needs coverage, mutation and fuzz wiring.
- Negative: the strictness is only as good as its enforcement: the `build` aggregate and the
  rule "never weaken a check" have to be kept in review.

## Open points

- Playwright and axe jobs join `build` with T-06 ([#14](https://github.com/Mozra-the-great/stuffcloud/issues/14))
  and T-05 ([#13](https://github.com/Mozra-the-great/stuffcloud/issues/13)); the OpenAPI drift
  check with A-01 ([#31](https://github.com/Mozra-the-great/stuffcloud/issues/31)).
- The image scan is scheduled for phase 3 in SPEC 14, but T-26
  ([#30](https://github.com/Mozra-the-great/stuffcloud/issues/30)) pulls it forward for the
  v0.1.0 image; to be reconciled there.

## Alternatives considered

- **Rely on the language's safety and a lighter pipeline (tests and a coverage number):**
  rejected in SPEC 4 and 14: Rust does not prevent logic bugs in authorisation, path handling
  or headers, and coverage alone does not show that tests check behaviour.
- **Path-filtered CI jobs:** not used; the `build` aggregate counts a skipped job as a
  failure and a filter could give a false green (CLAUDE.md, "CI").

## Addendum: Python CI helpers (2026-11-26, #161)

Decision 2 and 5 name mutation testing and "a surviving mutant is a missing test" for the Rust code.
The Python helpers in `scripts/ci/` fall under the same rule: several of them are security gates
whose only visible output is "pass" (the cookie, crypto and operator-domain gates, the npm license
gate, the container hardening gate), and a regression that makes one of them pass everything (an
inverted comparison, a `return True` on an error path, a regex that matches nothing) stays invisible,
because the tests execute the line and coverage does not check what it does.

- **Tool:** [mutmut](https://github.com/boxed/mutmut) 3 (BSD-3-Clause), pinned with hashes in
  `scripts/ci/requirements-mutmut.txt` (generated from `requirements-mutmut.in` with
  `pip-compile --generate-hashes`, installed with `--require-hashes`) and updated by Dependabot
  (`pip`, `/scripts/ci`). It is CI tooling only: nothing of it ships and the helpers stay
  standard-library only. Configuration is in the repository's `pyproject.toml` (`[tool.mutmut]`).
- **What is mutated:** every function of `scripts/ci/*.py` except the tests and
  `dev_stack_smoke.py`. That script drives a running Docker stack, has no pure function worth
  testing and patches `socket.getaddrinfo` when imported; the CI job `dev-stack` runs it for real.
  The Docker calls of `check_container_hardening.py` go through one function (`run`), which the tests
  replace, so that file is mutated completely.
- **Gate:** `mutmut run` always exits 0, so `scripts/ci/mutation_gate.py` reads
  `mutmut export-cicd-stats` and fails on a surviving mutant, a mutant without a test, a suspicious,
  skipped or interrupted one, a crash, a mutant that was never checked, and an empty run. A mutant
  that makes the tests hang (an endless loop) is a timeout and counts as caught, as with the time
  limit of `cargo mutants`.
- **CI:** job `mutation-python` in `ci.yml`, part of `build`. It never skips itself (decision 1):
  on a PR that touches neither `scripts/ci/` nor `pyproject.toml` its steps pass with nothing to do;
  every push to `main` and the nightly run (`deep-tests.yml`, with the report as an artifact) run the
  whole directory. The whole directory, not only the changed files, because a changed test or script
  can let a mutant of another file live and the full run is affordable (see Cost). The
  same job measures line and branch coverage of the helpers first (`coverage.py`, floor in
  `pyproject.toml`).
- **Equivalent mutants:** a mutant that provably cannot change behaviour gets `# pragma: no mutate`
  with the proof in a comment next to it, nothing else. Where a small change of the code removes the
  equivalent mutant (`rpartition` instead of `rsplit(...)[-1]`, a comparison with `== -1` instead of
  `< 0` for `str.find`), the code is changed instead of the mutant ignored.
- **Layout:** mutmut runs the tests in a copy (`mutants/`); the helpers find the repository from their
  own location, so `also_copy` in `pyproject.toml` copies the files their tests read. `mutants/` is
  ignored by git and by the helpers' own file walks. The helpers and their tests import each other
  by plain file name while mutmut names mutants after the file path (`scripts.ci.check_cookies`), so
  a pytest-only `scripts/ci/conftest.py` registers every helper under both names; the `unittest`
  run does not use it.
- **Cost:** 4 188 mutants, 16 minutes on a hosted runner with four cores (2026-12-23: 4 561 mutants,
  about 22 minutes, which changes nothing in what follows) (the job `e2e` runs 12 minutes
  in parallel). Measured first, as the issue asked: too long to run on every PR, short enough to run in
  full whenever the helpers change.
- **Alternatives considered:** mutating only the changed files on a PR (not chosen: a changed test or
  helper can let a mutant of another file live, and the helpers change rarely; mutmut accepts
  `mutmut run "scripts.ci.<module>.*"`, so it remains an optimisation if the run ever hurts);
  skipping the job on PRs that do not touch the helpers (not allowed, decision 1: the aggregate counts
  a skipped job as a failure, so the steps no-op instead); leaving the helpers to coverage alone
  (rejected: the first mutation run found 1 259 surviving mutants against 341 passing tests).

## Addendum: TypeScript logic of web/ (2026-11-26, #162)

The only gate of the frontend besides Playwright and axe is Vitest with a 95 % coverage floor, which shows
that a line ran and not that a wrong line would be noticed. `web/` has about 21 000 lines of non-test
TypeScript, and the logic that matters is in it: the Markdown sanitiser (`render.ts`: DOMPurify, the inert
re-parse, blocking remote pictures), the own parsers and encoders (JSON, JSON5, XML without DTD or
entities, Base64, the PNG writer, the SQL tokenizer), the arithmetic with many boundaries (subnet, UUID v7
ordering, units, timestamps, cron), the time limits of the workers, `src/pdf/` and `packages/tools`. The
rule of decisions 2 and 5 holds for it: a surviving mutant is a missing test.

- **Tool:** [StrykerJS](https://stryker-mutator.io/) 10 (`@stryker-mutator/core` and `vitest-runner`,
  Apache-2.0, already on the allow list), a `devDependency` of `apps/web` and `packages/tools`, in the
  pnpm lockfile and so in the npm license gate. `caniuse-lite` (CC-BY-4.0) comes with it through
  browserslist; it is data, in no production tree, and sits in `[dev_only]` of the policy with that
  reason.
- **What is mutated:** `apps/web/src/tools/*/**/*.ts`, `apps/web/src/pdf/**/*.ts` and
  `packages/tools/src/**/*.ts` without tests, the `manifest.ts` of each tool (static data checked by the manifest schema,
  which is mutated, and by `pnpm check-tools`) and `.d.ts` files. Not yet: `packages/api-client`
  (generated), `src/i18n/messages` (catalogues), `src/styles` (generated tokens) and the `.svelte`
  components (they render, the e2e specs with axe cover them); the components are to be revisited when the
  logic is clean. Every exclusion has its reason in the config, and a file is never excluded to get green.
- **Gate:** `thresholds.break: 100` with `coverageAnalysis: "perTest"`. A survivor, a mutant that no test
  covers and a run that mutated nothing fail it (a scope that matches no file throws); a mutant that makes
  the tests hang is a timeout and counts as caught, as with `cargo mutants`. String-literal mutants are not
  switched off. An equivalent mutant gets `// Stryker disable next-line <mutator>: <reason>` with the proof as
  the reason, nothing else; where a small change of the code removes it, the code changes.
- **CI:** job `web-mutants` in `ci.yml`, part of `build`, one leg per package. It never skips itself
  (decision 1): it mutates the scoped files the PR changes, with `--incremental` and the report cached from
  the last push to `main`, and a PR without such a file passes with nothing to do. Changed files, not the
  whole scope, because the full run takes much longer than a PR can wait (see Cost); every file a PR
  touches must therefore be clean. What that leaves out (a changed test or a shared helper that lets a
  mutant of an untouched file live) is what the full run in `deep-tests.yml` (`web-mutants-full`, sharded
  by file size, HTML and JSON reports as artifacts) finds. It ran on demand only while the progress list
  in #162 had survivors (a scheduled job that is red every night, or one that is allowed to fail, would
  weaken the check); the commit that closed the last one removed its `if:` line, and it runs nightly.
- **Layout:** the tests read files outside their package (`docs/design`, `packages/tools/src`), so Stryker
  instruments in place instead of in a sandbox copy. `vitest.stryker.config.ts` is the normal config with
  longer test timeouts, no coverage run and `STRYKER_SLOWDOWN`, which the tests that bound their run time
  (`timeBudget` in `tests/time-budget.ts`) multiply their limit by: the instrumented code is several times
  slower, and no other run changes. `STRYKER_TESTS` runs only the named test files while a survivor is being
  killed (never in CI).
- **Cost:** measured first, as the issue asked (figures per run in #162). The scope is 16 768 mutants in
  `apps/web` and 939 in `packages/tools`. The initial run (every test once, instrumented, with the coverage of
  every mutant) takes 11 minutes for `apps/web`, against two minutes for the plain Vitest run. The mutants then
  run at about 1.3 per second on six local workers, an endless-loop mutant costing its time limit. The tools
  (not `src/pdf`) in four shards on sixteen local workers took 2.3 to more than 3.5 hours each, and the end of a
  run is slow: the mutants of files whose tests use large inputs (QR codes scanned back, a regex that runs
  away, large documents) cost minutes each, because the tests that cover them run instrumented. One run of the
  whole scope is therefore hours, which is why the PR job takes the changed files (2 to 10 minutes on a
  hosted runner for a module of 500 to 1 000 mutants) and the full run is sharded and runs nightly (and on demand). The
  tests that hash megabytes in pure JavaScript had to learn to work in small pieces (the instrumented loops are
  far slower), see `hash-task.test.ts`. A mutant that is killed or a timeout in one environment can survive
  in another (the timeout counts as caught, but the test that kills it may not finish in time on a slower
  machine), so a module is only done when the PR job passes.
- **Alternatives considered:** the whole scope on every PR (not chosen: hours); `ignoreStatic` and
  disabling string-literal mutants (rejected by the issue and by decision 5: they hide exactly the missing
  assertions); a sandbox copy instead of in-place instrumentation (does not work: the tests read files
  outside their package); the TypeScript checker plugin, which drops mutants that do not compile (not
  needed so far; `pnpm typecheck` is its own gate, and it can be added if type-invalid survivors turn out
  to dominate).

## Addendum: Stryker layout after the art moved to kern (2026-12-02, #199, PR #207)

The "Layout" bullet above names `docs/design` among the files the tests read outside their package; since #199 part 2a
the app reads the pixel art from the kern package and no test reads `docs/design`. The tests still read `packages/tools/src`
and kern's files in `node_modules` from `apps/web`, so Stryker keeps instrumenting in place; nothing else about the layout
changes.

## Addendum: the WASM loader is mutated too (2026-12-09, T-12, PR #255)

"What is mutated" above lists `apps/web/src/tools/*/**/*.ts`, `apps/web/src/pdf/**/*.ts` and `packages/tools/src/**/*.ts`. Since
T-12 it also lists `apps/web/src/wasm/**/*.ts` (the shared asset loader, first used by `pdf-protect`), with the same gate and
the same exclusions; the scope is in `web/apps/web/stryker.config.mjs`. Since #141 (2026-12-23) it lists
`apps/web/src/account/**/*.ts` too: the session store and the rules of the account pages (ADR 0028).

## Addendum: cheaper mutation runs (2026-12-23)

The full run of `cargo mutants` on a push to `main` passed the limit of its jobs (60 minutes) and `mutation-python`
came close to its own (30 minutes) or took the memory of the runner. The decisions stand: the same mutants, limits,
shards and gates. What changed is how a mutant is built and tested:

- **Rust:** the profile `mutants` (`Cargo.toml`, `.cargo/mutants.toml`) inherits the test profile, builds incrementally,
  writes no debug data and optimises the dependencies. One shard of 216 mutants: 51 minutes before, 24 after, with the
  same result for every mutant.
- **Python:** 46 endless-loop mutants were 86 % of the work, because mutmut's time limit is a multiple of the time of the
  tests, and two tests scan the whole repository. These two are left out of the mutation run (they still run in
  `repo-checks`); the two mutants that only they noticed have tests of their own now. Each process gets
  2 GiB of address space, so a loop that fills a list fails its test instead of the runner.
- **Alternatives considered:** a lower `timeout_multiplier` (rejected: a timeout counts as caught, so a limit that is too
  tight would hide a survivor); more shards (not needed now); the full run only at night (would change decision 2, not
  needed now).

## Addendum: `web-mutants` in legs and without an earlier report (2026-12-24, #381)

The job for `apps/web` passed its limit of 60 minutes on a PR that moved many scoped files (#431). Two things change; the
scope, the gate and the limit stay:

- **Legs:** the changed files of `apps/web` are split over four legs by file size, with the split of the nightly run
  (`STRYKER_SHARD` now also applies to the list of changed files). `packages/tools` stays one leg. A leg without a
  file passes without starting Stryker. `web/tests/stryker-scope.test.ts` holds that every changed file is in exactly one leg,
  `scripts/ci/test_web_mutants_legs.py` that the workflow has every leg. One file is never split: a
  mutant that spans the line of a cut would be in no part.
- **No `--incremental`:** this replaces that part of "CI" in the addendum on the TypeScript logic. Stryker takes over "killed" from an
  earlier report when the mutated code and the text of the killing test did not change, and does not look at any other
  file. Tried on 2026-12-24: after the assertion in a helper of the test was made useless, the run with the
  report of before reused 5 of 5 results and passed with 100 %; the run without it found 4 survivors. With legs, a file would also get
  the report of whatever leg had it last. A run that reads no report cannot be wrong in this way.
- **Alternatives considered:** a cache key over everything a result depends on (a change of any helper, component,
  fixture or dependency drops the report, and then little is left to reuse); a higher limit (rejected).

## Addendum: the cases of a property test that opens a database (2026-12-24, #372, #381)

Decision 2 names 4096 cases, decision 3 names 500 000. Property tests that open a database file for every case were meant to run
fewer, growing with the square root of `PROPTEST_CASES` (#291). They never did: `proptest!` puts the variable over whatever
the configuration of the test says, so they ran the full number, took most of the time of the job `test`, and `proptest-deep`
was cancelled at its limit.

- **Now they run what was meant:** such a test uses `database_proptest!` (`crates/db/src/lib.rs`) and names its base, 12 to 64. A pull
  request runs 4 times the base (48 to 256 cases), the nightly run 44 times (528 to 2 816). This is fewer than ran
  before, decided by the maintainer. Tests without a database keep 4096 and 500 000.
- **What holds it:** a test starts the test program with `PROPTEST_CASES` set and counts the cases that really run;
  another one fails when a test of `crates/db` goes around the macro.
- **Nightly:** `proptest-deep` runs every `*properties` file of `crates/core`, not only two of them.
- **Alternatives considered:** 4096 cases on a pull request and a limit only at night (rejected: the time of the job
  `test` stays); more legs or a longer limit for the nightly job (not needed).

## Addendum: a second script that drives containers (2026-12-24, #36)

`scripts/ci/authentik_login.py` is not mutated and not in the coverage of the helpers, for the reason given for
`dev_stack_smoke.py` above: it does nothing but drive running containers. The CI job `authentik` runs it for real on every
pull request. No other helper is left out.

## Addendum: the full mutation run only at night (2026-12-25, #502)

Decision 2 had `cargo mutants` test every mutant on each push to `main`. That run took several hours on up to 12 runners, the
next merge cancelled it, so on a day with many merges it hardly ever finished, and every pull request waited longer for a runner.

- **Now:** a pull request tests the mutants of its lines, as before, and the nightly run (`mutants-full` in `deep-tests.yml`) tests all of
  them, in 24 shards instead of 16. A push to `main` tests none. Decided by the maintainer.
- **What it costs:** a gap that only two pull requests together open is found in the next night and not after some hours. The
  nightly run opens an issue when it is red.
- **The number of shards follows the code:** 36 since 2026-12-26 (#467), after the 24 took 73 to 120 of their 120 minutes and one was cut off.
- **Alternatives considered:** 48 shards on each push, 12 at once (tried in #511: nothing is tested less, but the run still did not
  finish between two merges); the lines of the push only (rejected: the pull request has tested them).

## Addendum: a mutant that breaks the test runner is no pass (2026-12-26, #553)

The score of StrykerJS is "caught" divided by "caught and alive". A mutant that ends as `RuntimeError` is in neither, so
`thresholds.break: 100` did not see it, and the run was green although no test had noticed the mutant. Ten mutants ended
that way in every nightly run, and 45 mutants of the SQL tokenizer could fill the memory of the runner for hours unnoticed (#467).

- **Gate:** `scripts/ci/web_mutation_gate.py` reads `mutation.json` after `stryker run`, in every leg of `web-mutants` and
  `web-mutants-full`. `Killed` and `Timeout` are caught, and `Ignored` is counted (it needs its proof, as before). `Survived`,
  `NoCoverage`, `RuntimeError`, `CompileError`, `Pending` and every status it does not know fail, and so does a missing or
  unreadable report. It is tested and mutated like the other helpers.
- **A report without any mutant** fails in the nightly run. In `web-mutants` it passes, because a pull request may change only files that
  have none (types). "Gate" in the addendum on the TypeScript logic says that Stryker fails a run that mutated nothing. That is so only for a scope that
  matches no file: with files but no mutant it has no score and passes.
- **The ten mutants** are caught by tests now, and the code stays as it is. Eight of them were errors while a module loads, so
  `tests/modules-load.test.ts` loads these modules within a test. Two were errors in promises that nobody waits for.
- **What it does not see:** a leg that loses its runner writes no report and runs no further step. It is red by itself.
- **Alternatives considered:** counting `RuntimeError` as caught (rejected: Stryker cannot tell whether a test would fail); a list of known
  exceptions (rejected: it hides the next one); building the tables at the first call (rejected: more code for the same result).

## Addendum: times of the nightly run (2026-12-29, #563)

Three nights were red because jobs were cut off at their limits, although no test failed. Each cause was in the tests or in the
code they run, so the limits, the cases and the scope stay as they are.

- **Rust mutants:** each test of `crates/db` and of the integration tests of `app` ran all migrations for its database. It
  now starts as a copy of a file that is migrated once for each test process: the tests of `db` take 7 s instead of 46, the
  integration tests 41 s instead of 74 (four threads, the profile `mutants`). Nothing else tests less: the migrations have
  tests of their own, and `check_schema` runs for each copy.
- **Miri and `proptest-deep`:** the check for easy passwords read its lists for each password and compared every word at every
  place. It reads them once now, with the same verdicts (ADR 0076, addendum). Its unit tests are two legs of their own:
  the two that measure the work for the worst passwords, and the others.
- **TypeScript mutants:** for a mutant in code that runs while a file loads Stryker runs every related test file until one fails, and Vitest
  begins with the longest ones. `web/stryker.sequencer.ts` begins with those that import the mutated file. Only the order changes.
- **48 shards** for the Rust mutants instead of 36: the slowest hosted runners take more than twice as long for the same tests as the
  fastest, and that decided which shards were cut off. The work shrinks by more than the twelve set-ups cost.
- **Warning:** the job `times` names every job that needed more than 80 % of its limit, on the page of the run and in the issue of a
  red night (`scripts/ci/job_times.py`).
- **Alternatives considered:** `ignoreStatic` of Stryker (rejected: it skips mutants); more shards for `apps/web` (not needed: one mutant
  took up to two minutes wherever it ran); fewer cases or skipped tests under Miri (rejected: a smaller check).
- **64 shards since 2026-12-30:** the first night with 48 shards had none cut off, but a shard took 75 minutes on average and up to
  101 of 120, depending on the runner (204 mutants each; 116 to 206 s for the unchanged tests). More shards, not more time.

## Links

- [SPEC 4](../SPEC.md#4-architecture-overview), [14](../SPEC.md#14-quality-ci-and-testing), [15](../SPEC.md#15-phases)
- PR [#101](https://github.com/Mozra-the-great/stuffcloud/pull/101) (pipeline), [#107](https://github.com/Mozra-the-great/stuffcloud/pull/107) (frontend jobs in `build`), [#109](https://github.com/Mozra-the-great/stuffcloud/pull/109) (npm license gate), PR [#171](https://github.com/Mozra-the-great/stuffcloud/pull/171) (Python CI helpers, addendum), PR [#180](https://github.com/Mozra-the-great/stuffcloud/pull/180) (TypeScript logic of web/, addendum)
- [ADR 0001](0001-stack.md), [ADR 0006](0006-edge-and-core.md)
