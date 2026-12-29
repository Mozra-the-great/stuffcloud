import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import type { ViteUserConfig } from 'vitest/config';
import type { TestSpecification, Vitest } from 'vitest/node';
import appConfig from '../apps/web/vitest.stryker.config.ts';
import toolsConfig from '../packages/tools/vitest.stryker.config.ts';
import NearestFirst, { importsDirectly } from '../stryker.sequencer.ts';

let directory = '';

beforeEach(() => {
  directory = mkdtempSync(join(tmpdir(), 'stryker-sequencer-'));
});

afterEach(() => {
  rmSync(directory, { recursive: true, force: true });
});

describe('importsDirectly', () => {
  const imports = (text: string): boolean =>
    importsDirectly('/web/tests/tools/a.test.ts', text, '/web/src/tools/a.ts');

  it.each([
    "import { a } from '../../src/tools/a.ts';",
    'import { a } from "../../src/tools/a.ts";',
    "import {\n  a,\n  type B,\n} from '../../src/tools/a.ts';",
    "import '../../src/tools/a.ts';",
    "const { a } = await import('../../src/tools/a.ts');",
    "const { a } = await import(\n  '../../src/tools/a.ts'\n);",
    "import { b } from './b.ts';\nimport { a } from '../../src/tools/a.ts';",
  ])('finds %j', (text) => {
    expect(imports(text)).toBe(true);
  });

  it.each([
    '',
    "import { a } from '../../src/tools/aa.ts';",
    "import { a } from '../src/tools/a.ts';",
    "import { a } from 'src/tools/a.ts';",
    "const path = '../../src/tools/a.ts';",
  ])('does not find it in %j', (text) => {
    expect(imports(text)).toBe(false);
  });
});

describe('the order of the test files', () => {
  /** The names of the files as they run: `page` is the largest and `near` the smallest. */
  async function order(related: string[] | undefined): Promise<string[]> {
    const texts = {
      page: `import '../src/page.ts';${' '.repeat(500)}`,
      helper: `import './near.test.ts';${' '.repeat(300)}`,
      nearer: `import './mutated.ts';${' '.repeat(100)}`,
      near: "import './mutated.ts';",
    };
    const project = { name: '', config: { isolate: true, sequence: { groupOrder: 0 } } };
    const files = Object.entries(texts).map(([name, text]) => {
      const moduleId = join(directory, `${name}.test.ts`);
      writeFileSync(moduleId, text);
      return { moduleId, project } as unknown as TestSpecification;
    });
    const context = {
      config: { related },
      cache: { getTestSpecificationResult: () => undefined },
    } as unknown as Vitest;
    const sorted = await new NearestFirst(context).sort(files.reverse());
    expect(new Set(sorted)).toEqual(new Set(files));
    expect(sorted).toHaveLength(files.length);
    return sorted.map(({ moduleId }) => moduleId.slice(directory.length + 1, -'.test.ts'.length));
  }

  it('begins with the ones that import the mutated file, and keeps the order otherwise', async () => {
    expect(await order([join(directory, 'mutated.ts')])).toEqual([
      'nearer',
      'near',
      'page',
      'helper',
    ]);
  });

  it('is the one of Vitest when no test file imports it, and without one mutated file', async () => {
    const usual = ['page', 'helper', 'nearer', 'near'];
    expect(await order([join(directory, 'other.ts')])).toEqual(usual);
    expect(await order(undefined)).toEqual(usual);
    expect(await order([])).toEqual(usual);
    expect(await order([join(directory, 'mutated.ts'), join(directory, 'b.ts')])).toEqual(usual);
  });

  it('is used by the mutation runs of both packages', () => {
    const configs: readonly ViteUserConfig[] = [appConfig, toolsConfig];
    for (const config of configs) {
      expect(config.test?.sequence?.sequencer).toBe(NearestFirst);
    }
  });
});
