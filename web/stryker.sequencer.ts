import { readFileSync } from 'node:fs';
import { dirname, resolve } from 'node:path';
import { BaseSequencer, type TestSpecification } from 'vitest/node';

/** `… from './a.ts'`, `import './a.ts'`, `import('./a.ts')`: only paths, never packages. */
const IMPORTED = /(?:\bfrom|\bimport)\s*\(?\s*['"](\.[^'"]+)['"]/g;

/** Whether the text of the file `path` imports the file `target` itself, not through another one. */
export function importsDirectly(path: string, text: string, target: string): boolean {
  const wanted = resolve(target);
  return [...text.matchAll(IMPORTED)].some(
    ([, specifier = '']) => resolve(dirname(path), specifier) === wanted,
  );
}

/**
 * The order of the test files when Stryker runs a mutant (#563): first the ones that import the mutated file. A run
 * ends at the first test that fails, and that is nearly always one of them. Vitest begins with the longest files. For a
 * mutant in code that runs while a file loads Stryker runs every test file that the mutated one is part of, so hundreds of
 * tests of whole pages went before the one that notices, up to two minutes for each mutant.
 *
 * It is only the order: every test that ran before still runs, until one fails.
 */
export default class NearestFirst extends BaseSequencer {
  readonly #texts = new Map<string, string>();

  override async sort(files: TestSpecification[]): Promise<TestSpecification[]> {
    const sorted = await super.sort(files);
    // One file for a mutant, all of them for the first run, which has to run every test anyway.
    const [mutated, ...others] = this.ctx.config.related ?? [];
    if (mutated === undefined || others.length > 0) {
      return sorted;
    }
    const near = new Set(
      sorted.filter(({ moduleId }) => importsDirectly(moduleId, this.#text(moduleId), mutated)),
    );
    return [...near, ...sorted.filter((file) => !near.has(file))];
  }

  /** The text of a test file, read once: no test file changes during a run. */
  #text(path: string): string {
    const text = this.#texts.get(path) ?? readFileSync(path, 'utf8');
    this.#texts.set(path, text);
    return text;
  }
}
