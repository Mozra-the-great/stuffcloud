import { describe, expect, it } from 'vitest';
import {
  MAX_INPUT_CHARS,
  MAX_NODES,
  MAX_OUTPUT_CHARS,
  MAX_TOTAL_CHARS,
  checkData,
  convert,
  isFormat,
  isInput,
  outputEstimate,
  type ConvertError,
  type Format,
  type Input,
  type Note,
  type Output,
} from '../../src/tools/json-yaml-xml/convert.ts';
import { MAX_DEPTH } from '../../src/tools/json-formatter/json.ts';

// What the other convert tests leave open (issue #162, StrykerJS survivors): the exact shape of every
// error (a field that is absent is absent, not `undefined`), the limits at exactly the limit, the notes
// of every direction, the YAML reader's options, and the guards on values that are not objects.

const base: Omit<Input, 'from' | 'to' | 'text'> = {
  indent: 2,
  sortKeys: false,
  rootName: 'root',
  typed: false,
  declaration: false,
};

function run(from: Format, to: Format, text: string, extra: Partial<Input> = {}): Output {
  return convert({ ...base, from, to, text, ...extra });
}

function ok(from: Format, to: Format, text: string, extra: Partial<Input> = {}): string {
  const result = run(from, to, text, extra);
  if (!result.ok) {
    throw new Error(`failed: ${JSON.stringify(result.error)}`);
  }
  return result.text;
}

function notesOf(
  from: Format,
  to: Format,
  text: string,
  extra: Partial<Input> = {},
): readonly Note[] {
  const result = run(from, to, text, extra);
  if (!result.ok) {
    throw new Error(`failed: ${JSON.stringify(result.error)}`);
  }
  return result.notes;
}

function error(from: Format, to: Format, text: string, extra: Partial<Input> = {}): ConvertError {
  const result = run(from, to, text, extra);
  if (result.ok) {
    throw new Error(`converted without an error: ${result.text.slice(0, 200)}`);
  }
  return result.error;
}

/** `levels` arrays inside each other: the innermost one is empty. */
function nested(levels: number): unknown {
  let value: unknown = [];
  for (let level = 1; level < levels; level += 1) {
    value = [value];
  }
  return value;
}

function limitError(run: () => unknown): ConvertError {
  try {
    run();
  } catch (caught: unknown) {
    const { error: found } = caught as { error: ConvertError };
    return found;
  }
  throw new Error('did not fail');
}

describe('guards', () => {
  it('knows only the three formats, by their exact names', () => {
    expect(isFormat(undefined)).toBe(false);
    expect(isFormat(['json'])).toBe(false);
    expect(isFormat({})).toBe(false);
    expect(isFormat('JSON')).toBe(false);
    expect(isFormat('json ')).toBe(false);
  });

  it('does not throw on a value that is not an object', () => {
    const input: Input = { ...base, from: 'json', to: 'json', text: '{}' };
    expect(isInput(undefined)).toBe(false);
    expect(isInput(5)).toBe(false);
    expect(isInput(true)).toBe(false);
    expect(isInput('text')).toBe(false);
    expect(isInput({})).toBe(false);
    expect(isInput(input)).toBe(true);
  });
});

describe('the shape of a read error', () => {
  it('leaves out what a JSON error does not say', () => {
    expect(error('json', 'yaml', '[1,')).toStrictEqual({
      where: 'read',
      format: 'json',
      code: 'unexpectedEnd',
      line: 1,
      column: 4,
      expected: 'value',
    });
    expect(error('json', 'yaml', '[01]')).toStrictEqual({
      where: 'read',
      format: 'json',
      code: 'badNumber',
      line: 1,
      column: 2,
      found: '01',
    });
    expect(error('json', 'yaml', '[1 2]')).toStrictEqual({
      where: 'read',
      format: 'json',
      code: 'unexpectedChar',
      line: 1,
      column: 4,
      found: '2',
      expected: 'commaOrBracket',
    });
  });

  it('names the limit of a JSON document that is nested too deeply', () => {
    const text = `${'['.repeat(MAX_DEPTH + 1)}${']'.repeat(MAX_DEPTH + 1)}`;
    expect(error('json', 'yaml', text)).toMatchObject({
      where: 'read',
      format: 'json',
      code: 'tooDeep',
      max: MAX_DEPTH,
    });
    expect(error('json', 'yaml', '[1,')).not.toHaveProperty('max');
  });

  it('leaves out what an XML error does not say', () => {
    expect(error('xml', 'json', '<a>')).toStrictEqual({
      where: 'read',
      format: 'xml',
      code: 'unexpectedEnd',
      line: 1,
      column: 4,
      found: 'a',
    });
    expect(error('xml', 'json', '<a></b>')).toStrictEqual({
      where: 'read',
      format: 'xml',
      code: 'mismatchedTag',
      line: 1,
      column: 6,
      found: 'b',
      expected: 'a',
    });
    expect(error('xml', 'json', '<a/><b/>')).toStrictEqual({
      where: 'read',
      format: 'xml',
      code: 'multipleRoots',
      line: 1,
      column: 5,
    });
  });

  it('gives the YAML reader its own words, and no more than the position', () => {
    expect(error('yaml', 'json', 'a: 1\na: 2')).toStrictEqual({
      where: 'read',
      format: 'yaml',
      code: 'DUPLICATE_KEY',
      line: 2,
      column: 1,
      detail: 'Map keys must be unique',
    });
    expect(error('yaml', 'json', 'a: [1')).toStrictEqual({
      where: 'read',
      format: 'yaml',
      code: 'BAD_INDENT',
      line: 1,
      column: 6,
      detail: 'Flow sequence in block collection must be sufficiently indented and end with a ]',
    });
  });

  it('reads YAML 1.2 core whatever the document says about its version', () => {
    expect(
      JSON.parse(ok('yaml', 'json', '%YAML 1.1\n---\nb: &b {x: 1}\nc:\n  <<: *b\n  y: 2\nd: yes')),
    ).toEqual({
      b: { x: 1 },
      c: { '<<': { x: 1 }, y: 2 },
      d: 'yes',
    });
  });

  it('refuses an alias that is not defined as a read error, and a throw that is not one of ours', () => {
    expect(error('yaml', 'json', 'a: *x')).toEqual({
      where: 'read',
      format: 'yaml',
      code: 'aliasLimit',
      max: 50,
    });
    const hostile = {
      ...base,
      from: 'json',
      to: 'json',
      get text(): string {
        throw new RangeError('boom');
      },
    } as unknown as Input;
    expect(() => convert(hostile)).toThrow('boom');
  });
});

describe('numbers that XML text stands for', () => {
  const typed = (xml: string): unknown =>
    (JSON.parse(ok('xml', 'json', xml, { typed: true })) as { a: unknown }).a;

  it('turns exactly the numbers JSON writes into numbers', () => {
    expect(typed('<a>1.25</a>')).toBe(1.25);
    expect(typed('<a>-0.5</a>')).toBe(-0.5);
    expect(typed('<a>10</a>')).toBe(10);
    expect(typed('<a>0</a>')).toBe(0);
  });

  it('keeps every other text as it is, even one that a number reads back the same', () => {
    expect(typed('<a>1e+21</a>')).toBe('1e+21');
    expect(typed('<a>007</a>')).toBe('007');
    expect(typed('<a> 5</a>')).toBe(' 5');
    expect(typed('<a>5 </a>')).toBe('5 ');
    expect(typed('<a>1.</a>')).toBe('1.');
    expect(typed('<a>.5</a>')).toBe('.5');
    expect(typed('<a>+5</a>')).toBe('+5');
    expect(typed('<a>Infinity</a>')).toBe('Infinity');
  });
});

describe('where a value that cannot be written is', () => {
  it('names a list, a key that is no identifier and a key that is', () => {
    expect(error('yaml', 'json', 'a: [1, .nan]')).toStrictEqual({
      where: 'write',
      format: 'json',
      code: 'notFinite',
      found: 'NaN',
      path: '$.a[1]',
    });
    expect(error('yaml', 'json', '"a b": [.inf]').path).toBe('$["a b"][0]');
    expect(error('yaml', 'json', '"1a": .inf').path).toBe('$["1a"]');
    expect(error('yaml', 'json', 'a_$1: .inf').path).toBe('$.a_$1');
    expect(error('yaml', 'json', '"a-b": .inf').path).toBe('$["a-b"]');
    expect(error('yaml', 'json', '[.inf]').path).toBe('$[0]');
  });

  it('says what kind of thing is no data', () => {
    expect(error('yaml', 'json', 'a: !!binary aGk=')).toStrictEqual({
      where: 'write',
      format: 'json',
      code: 'notData',
      found: 'object',
      path: '$.a',
    });
    for (const [value, found] of [
      [undefined, 'undefined'],
      [() => 1, 'function'],
      [Symbol('s'), 'symbol'],
      [10n, 'bigint'],
      [new Date(0), 'object'],
      [new Map(), 'object'],
    ] as const) {
      expect(limitError(() => checkData(value, true))).toStrictEqual({
        where: 'write',
        format: 'json',
        code: 'notData',
        found,
        path: '$',
      });
    }
  });

  it('names the path of a list inside a list, without anything found', () => {
    expect(error('json', 'xml', '{"a":{"b":[[1]]}}')).toStrictEqual({
      where: 'write',
      format: 'xml',
      code: 'nestedArray',
      path: '$.a.b[0]',
    });
  });

  it('names the element and the key of an XML name that is wrong', () => {
    expect(error('json', 'xml', '{"1a": 1}')).toStrictEqual({
      where: 'write',
      format: 'xml',
      code: 'badName',
      path: '$["1a"]',
      found: '1a',
    });
  });
});

describe('the limits, at exactly the limit', () => {
  it('accepts an input of the longest length and refuses one character more', () => {
    const padded = (length: number): string => `[1]${' '.repeat(length - 3)}`;
    expect(ok('json', 'json', padded(MAX_INPUT_CHARS), { indent: 0 })).toBe('[1]');
    expect(error('json', 'json', padded(MAX_INPUT_CHARS + 1))).toStrictEqual({
      where: 'limit',
      format: 'json',
      code: 'inputTooLarge',
      max: MAX_INPUT_CHARS,
    });
  });

  it('accepts the most values and refuses one more', () => {
    expect(checkData(new Array<number>(MAX_NODES - 1).fill(0), true).nodes).toBe(MAX_NODES);
    expect(limitError(() => checkData(new Array<number>(MAX_NODES).fill(0), true))).toStrictEqual({
      where: 'limit',
      format: 'json',
      code: 'tooManyValues',
      max: MAX_NODES,
    });
  });

  it('accepts the deepest nesting and refuses one level more', () => {
    expect(checkData(nested(MAX_DEPTH), true).nodes).toBe(MAX_DEPTH);
    expect(limitError(() => checkData(nested(MAX_DEPTH + 1), true))).toStrictEqual({
      where: 'limit',
      format: 'json',
      code: 'tooDeep',
      max: MAX_DEPTH,
    });
  });

  it('accepts the most characters and refuses one more', () => {
    expect(checkData('x'.repeat(MAX_TOTAL_CHARS), true).characters).toBe(MAX_TOTAL_CHARS);
    expect(limitError(() => checkData('x'.repeat(MAX_TOTAL_CHARS + 1), true))).toStrictEqual({
      where: 'limit',
      format: 'json',
      code: 'tooLarge',
      max: MAX_TOTAL_CHARS,
    });
    expect(limitError(() => checkData(['x'.repeat(MAX_TOTAL_CHARS), 'y'], true)).code).toBe(
      'tooLarge',
    );
  });

  it('accepts a result of the largest estimate and refuses a larger one', () => {
    // A list of 52 values, written without indentation: 8 per value and 6 per character. Fifty
    // of them are one text of 333 000 characters and its 49 YAML aliases, the other two are
    // texts of 8 298 characters: 8 * 53 + 6 * (50 * 333 000 + 2 * 8 298) = 100 000 000.
    const long = 'x'.repeat(333_000);
    const document = (extra: number): string =>
      [
        `- &a ${long}`,
        ...new Array<string>(49).fill('- *a'),
        `- ${'y'.repeat(8298 + extra)}`,
        `- ${'y'.repeat(8298)}`,
      ].join('\n');
    const exact = checkData(
      [...new Array<string>(50).fill(long), 'y'.repeat(8298), 'y'.repeat(8298)],
      true,
    );
    expect(exact.nodes).toBe(53);
    expect(outputEstimate(exact, 0)).toBe(MAX_OUTPUT_CHARS);
    expect(ok('yaml', 'json', document(0), { indent: 0 }).length).toBeGreaterThan(16_000_000);
    expect(error('yaml', 'json', document(1), { indent: 0 })).toStrictEqual({
      where: 'limit',
      format: 'json',
      code: 'tooLarge',
      max: MAX_OUTPUT_CHARS,
    });
  });
});

describe('the notes of a conversion', () => {
  const big = '{"a": 12345678901234567890, "b": null}';

  it('says how many numbers JSON had too many digits for, when it is read', () => {
    expect(notesOf('json', 'yaml', big)).toStrictEqual([{ kind: 'bigNumbers', count: 1 }]);
    expect(notesOf('json', 'yaml', '{"a": 1}')).toStrictEqual([]);
  });

  it('says nothing about digits when the JSON is written as it was read', () => {
    expect(notesOf('json', 'json', big)).toStrictEqual([]);
  });

  it('counts the nulls only when the result is XML', () => {
    expect(notesOf('json', 'xml', '{"a": null, "b": [null], "c": 1}')).toStrictEqual([
      { kind: 'nulls', count: 2 },
    ]);
    expect(notesOf('json', 'xml', '{"a": 1}')).toStrictEqual([]);
    expect(notesOf('json', 'yaml', '{"a": null}')).toStrictEqual([]);
    expect(notesOf('yaml', 'xml', 'a: null')).toStrictEqual([{ kind: 'nulls', count: 1 }]);
  });

  it('keeps the note about digits next to the one about nulls', () => {
    expect(notesOf('json', 'xml', '{"a": 12345678901234567890, "b": null}')).toStrictEqual([
      { kind: 'bigNumbers', count: 1 },
      { kind: 'nulls', count: 1 },
    ]);
  });

  it('has no note for a document that comes from YAML or XML', () => {
    expect(notesOf('yaml', 'json', 'a: 1')).toStrictEqual([]);
    expect(notesOf('xml', 'json', '<a>1</a>')).toStrictEqual([]);
    expect(notesOf('xml', 'yaml', '<a>1</a>')).toStrictEqual([]);
  });
});

describe('writing', () => {
  it('writes a value that two places share in full, without an anchor', () => {
    expect(ok('yaml', 'yaml', 'a: &x {k: 1}\nb: *x')).toBe('a:\n  k: 1\nb:\n  k: 1\n');
  });

  it('sorts keys by code unit, whatever order they come in, and keeps null and nested values', () => {
    expect(
      ok('yaml', 'json', 'd: 1\nc: null\nb: {z: 1, y: [2]}\na: 4', { sortKeys: true, indent: 0 }),
    ).toBe('{"a":4,"b":{"y":[2],"z":1},"c":null,"d":1}');
    expect(ok('yaml', 'json', 'a: 1\nb: 2\nc: 3\nd: 4\ne: 5', { sortKeys: true, indent: 0 })).toBe(
      '{"a":1,"b":2,"c":3,"d":4,"e":5}',
    );
    expect(ok('yaml', 'json', 'b: 1\na: 2\nB: 3\nA: 4', { sortKeys: true, indent: 0 })).toBe(
      '{"A":4,"B":3,"a":2,"b":1}',
    );
    expect(ok('yaml', 'json', 'a: [null, {c: 1, b: null}]', { sortKeys: true, indent: 0 })).toBe(
      '{"a":[null,{"b":null,"c":1}]}',
    );
  });

  it('writes JSON to JSON in the indent asked for', () => {
    expect(ok('json', 'json', '{"a":[1]}', { indent: 'tab' })).toBe('{\n\t"a": [\n\t\t1\n\t]\n}');
    expect(ok('json', 'json', '{"a":[1]}', { indent: 4 })).toBe(
      '{\n    "a": [\n        1\n    ]\n}',
    );
  });
});
