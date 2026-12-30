# Web: tests, budgets, measurements, scripts

## `web/apps/web`

- `perf-budgets.json`: budgets of the shell and of `pages`, Lighthouse minimums
- `stryker.config.mjs`, `vitest.stryker.config.ts`: mutation testing; shared options and the scope helper in
  `web/stryker.shared.mjs`, the order of the test files for a mutant in `web/stryker.sequencer.ts`
- `tests/`: unit and component tests

## `web/apps/web/e2e`

Playwright; how to write a spec: its `README.md`.

- `app/`: test-only tools
- `serving/`: `pnpm --filter @stuffcloud/web e2e:serving`: isolation, service workers and the warning page in both
  browsers, against the Caddy of `tests/serving/browser_stack.py`
- `specs/`: the specs
- `support/a11y.ts`: axe gate
- `support/keyboard.ts`: keyboard helpers
- `support/network.ts`: privacy check
- `support/passkeys.ts`: passkeys (virtual authenticator, stub)

## `web/apps/web/scripts`

- `check-budgets.ts`, `perf-budget.ts`: the gzip budgets
- `check-tools.ts`: check-tools, validates the manifests
- `lighthouse.ts`: the Lighthouse gate
- `new-tool.ts`: new-tool, creates a tool
- `service-worker.ts`: emits `/sw.js`

## `web/apps/web/bench`

Animation benchmark: `node bench/run.ts bench|verify|size`; ADR 0008.

## `web/apps/web/perf`

Large-file measurements.

- `background-models.ts`: the background-removal spike:
  `node perf/background-models.ts --model <file> --kind u2netp|birefnet-lite`; ADR 0024
- `background-set.ts`: the generated set of `perf/background-models.ts`
- `image-large.ts`: `pnpm e2e:build && node perf/image-large.ts`
- `image-memory.ts`: the memory of two 50-megapixel edits: `node perf/image-memory.ts`
- `pdf-compress-grey.ts`: grey pictures with a profile: `node perf/pdf-compress-grey.ts`
- `pdf-compress-kinds.ts`: the picture kinds of `pdf-compress` (CCITT, JBIG2, JPEG 2000, indexed, CMYK; ADR 0022
  addendum), about a minute: `node perf/pdf-compress-kinds.ts`
- `pdf-compress.ts`: the measurement behind ADR 0022
- `pdf-large.ts`: `pnpm e2e:build && node perf/pdf-large.ts`

## `web/tests`

- `lint-config.test.ts`: a deliberate `any` must fail lint
- `stryker-scope.test.ts`: the shares of the mutation run are the whole scope
- `stryker-sequencer.test.ts`: the tests of the mutated file run first, and none is left out
