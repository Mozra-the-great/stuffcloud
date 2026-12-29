import { defineConfig, mergeConfig } from 'vitest/config';
import NearestFirst from '../../stryker.sequencer.ts';
import base from './vitest.config.ts';

// The Vitest config StrykerJS runs (stryker.config.mjs): the same tests, only with longer timeouts. The
// instrumented sources and the per-test coverage make a test several times slower, and a test that
// is fast enough in the normal run would otherwise fail the initial run of Stryker. A mutant that
// hangs still ends at Stryker's own time limit (`timeoutMS`), which counts as caught.
export default mergeConfig(
  base,
  defineConfig({
    test: {
      testTimeout: 60_000,
      hookTimeout: 60_000,
      coverage: { enabled: false },
      // The tests of the mutated file first, because a run ends at the first failure.
      sequence: { sequencer: NearestFirst },
    },
  }),
);
