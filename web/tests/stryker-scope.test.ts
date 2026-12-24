import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, relative, resolve } from 'node:path';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { scope } from '../stryker.shared.mjs';

// The scope of the mutation runs. The PR job gives every leg the list of changed files and a share, and
// a file that is in no share would leave its mutants untested on a green job (#381).
const workspaceRoot = resolve(import.meta.dirname, '..');
const LEGS = [0, 1, 2, 3];
const FILES: Readonly<Record<string, number>> = {
  'src/a.ts': 900,
  'src/b.ts': 500,
  'src/c.ts': 500,
  'src/deep/d.ts': 300,
  'src/deep/e.ts': 20,
  'src/f.ts': 1,
};
const ALL = Object.keys(FILES).sort();

let directory = '';

beforeEach(() => {
  vi.stubEnv('STRYKER_CHANGED_FILES_FILE', undefined);
  vi.stubEnv('STRYKER_SHARD', undefined);
  directory = mkdtempSync(join(tmpdir(), 'stryker-scope-'));
  mkdirSync(join(directory, 'src/deep'), { recursive: true });
  for (const [path, size] of Object.entries(FILES)) {
    writeFileSync(join(directory, path), 'x'.repeat(size));
  }
  writeFileSync(join(directory, 'src/a.test.ts'), 'x'.repeat(5000));
});

afterEach(() => {
  vi.unstubAllEnvs();
  rmSync(directory, { recursive: true, force: true });
});

function files(): string[] {
  return scope(directory, ['src/**/*.ts'], [/\.test\.ts$/]);
}

/** Writes the list of the CI job: paths relative to `web/`. */
function changed(paths: readonly string[]): void {
  const list = join(directory, 'changed.txt');
  const lines = paths.map((path) =>
    relative(workspaceRoot, join(directory, path)).replaceAll('\\', '/'),
  );
  writeFileSync(list, `${lines.join('\n')}\n`);
  vi.stubEnv('STRYKER_CHANGED_FILES_FILE', list);
}

function legs(count: number): string[][] {
  return Array.from({ length: count }, (_, index) => {
    vi.stubEnv('STRYKER_SHARD', `${String(index)}/${String(count)}`);
    return files();
  });
}

describe('the scope of a mutation run', () => {
  it('is every file without a list and a share', () => {
    expect(files()).toEqual(ALL);
  });

  it('is the changed files of the scope with a list', () => {
    changed(['src/f.ts', 'src/a.test.ts', 'src/gone.ts', 'src/deep/d.ts', 'other/a.ts']);
    expect(files()).toEqual(['src/deep/d.ts', 'src/f.ts']);
  });

  it.each([1, 2, 3, 4, 7])('has every file in exactly one of %i shares', (count) => {
    expect(legs(count).flat().sort()).toEqual(ALL);
  });

  it('has every changed file in exactly one leg, whatever changed', () => {
    for (let bits = 0; bits < 2 ** ALL.length; bits += 1) {
      const some = ALL.filter((_, index) => (bits & (1 << index)) !== 0);
      changed(some);
      expect(legs(LEGS.length).flat().sort()).toEqual(some);
    }
  });

  it('splits the changed files by their size and not the whole scope', () => {
    changed(['src/a.ts', 'src/b.ts', 'src/c.ts', 'src/deep/d.ts', 'src/deep/e.ts']);
    expect(legs(2)).toEqual([
      ['src/a.ts', 'src/deep/d.ts'],
      ['src/b.ts', 'src/c.ts', 'src/deep/e.ts'],
    ]);
  });

  it('gives a leg nothing when fewer files changed than there are legs', () => {
    changed(['src/f.ts']);
    expect(legs(LEGS.length)).toEqual([['src/f.ts'], [], [], []]);
    changed([]);
    expect(legs(LEGS.length)).toEqual([[], [], [], []]);
  });

  it.each(['', '4/4', '0/0', '1', '-1/4', '0/4 '])('refuses the share "%s"', (shard) => {
    changed([]);
    vi.stubEnv('STRYKER_SHARD', shard);
    expect(files).toThrow(/^STRYKER_SHARD /);
  });

  it('refuses a pattern that matches no file, and a list that is missing', () => {
    expect(() => scope(directory, ['lib/**/*.ts'], [])).toThrow('matches no file');
    vi.stubEnv('STRYKER_CHANGED_FILES_FILE', join(directory, 'missing.txt'));
    expect(files).toThrow('ENOENT');
  });
});
