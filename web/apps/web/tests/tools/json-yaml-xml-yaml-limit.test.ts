import { describe, expect, it, vi } from 'vitest';
import type * as YamlModule from 'yaml';

// The YAML reader gives up on a document nested too deeply with a stack overflow, which it reports
// as `RESOURCE_EXHAUSTION`. Where that happens depends on the stack, so the reader is stubbed to
// report it (issue #162, StrykerJS): the error must become our own limit, with its number.
const stub = vi.hoisted<{ errors: unknown }>(() => ({ errors: undefined }));

vi.mock('yaml', async (importOriginal) => {
  const actual: typeof YamlModule = await importOriginal();
  return {
    ...actual,
    parseDocument: (...args: Parameters<typeof actual.parseDocument>) =>
      stub.errors === undefined
        ? actual.parseDocument(...args)
        : { errors: stub.errors, toJS: () => ({}) },
  };
});

const { convert } = await import('../../src/tools/json-yaml-xml/convert.ts');
const { MAX_DEPTH } = await import('../../src/tools/json-formatter/json.ts');

describe('a YAML document the reader cannot nest any deeper', () => {
  it('is a document nested too deeply, with the limit and the position', () => {
    stub.errors = [
      { code: 'RESOURCE_EXHAUSTION', pos: [4, 5], message: 'Maximum call stack size exceeded' },
    ];
    try {
      const result = convert({
        from: 'yaml',
        to: 'json',
        text: 'a:\n  [',
        indent: 2,
        sortKeys: false,
        rootName: 'root',
        typed: false,
        declaration: false,
      });
      expect(result).toStrictEqual({
        ok: false,
        error: {
          where: 'read',
          format: 'yaml',
          code: 'tooDeep',
          max: MAX_DEPTH,
          line: 2,
          column: 2,
          detail: 'Maximum call stack size exceeded',
        },
      });
    } finally {
      stub.errors = undefined;
    }
  });
});
