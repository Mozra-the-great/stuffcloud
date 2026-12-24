import { afterEach, describe, expect, it } from 'vitest';
import { i18n } from '../../src/i18n/index.ts';
import {
  describeChar,
  formatJson,
  formatPath,
  locate,
  parseJson,
  parsePath,
  pathAt,
  toValue,
  valueAt,
  type JsonError,
  type JsonExpected,
  type JsonFeature,
  type JsonNode,
} from '../../src/tools/json-formatter/json.ts';
import { featureList, jsonProblemText } from '../../src/tools/json-formatter/messages.ts';

// The edges of the JSON reader, writer and path code that the first measurement of mutation
// testing found open (#162). Characters that are hard to see are built from their code.

afterEach(() => {
  i18n.setLocale('en');
});

const LS = String.fromCharCode(0x2028);
const PS = String.fromCharCode(0x2029);
const NBSP = String.fromCharCode(0xa0);

function node(text: string, strict = false): JsonNode {
  const result = parseJson(text, { strict });
  if (!result.ok) {
    throw new Error(`not parsed: ${JSON.stringify(result.error)}`);
  }
  return result.node;
}

function error(text: string, strict = false): JsonError {
  const result = parseJson(text, { strict });
  if (result.ok) {
    throw new Error('parsed without an error');
  }
  return result.error;
}

describe('locate: an offset on a line break itself', () => {
  it('is still on the line it ends, one column after the last character', () => {
    expect(locate('a\nb', 1)).toEqual({ line: 1, column: 2 });
    expect(locate('a\rb', 1)).toEqual({ line: 1, column: 2 });
    expect(locate('a\r\nb', 1)).toEqual({ line: 1, column: 2 });
    // The line feed of a carriage return and line feed is the same break, and the offset is on it.
    expect(locate('a\r\nb', 2)).toEqual({ line: 1, column: 3 });
    expect(locate('a\nb', 2)).toEqual({ line: 2, column: 1 });
    expect(locate('a\r\nb', 3)).toEqual({ line: 2, column: 1 });
  });
});

describe('describeChar: where the control characters end', () => {
  it.each([
    [0x1f, 'U+001F'],
    [0x20, ' '],
    [0x7e, '~'],
    [0x7f, 'U+007F'],
    [0x80, 'U+0080'],
    [0x9f, 'U+009F'],
    [0xa0, NBSP],
    [0xe9, String.fromCharCode(0xe9)],
    [0x2027, String.fromCharCode(0x2027)],
    [0x2028, 'U+2028'],
    [0x2029, 'U+2029'],
    [0x202a, String.fromCharCode(0x202a)],
  ])('shows U+%s as %j', (code, shown) => {
    expect(describeChar(String.fromCharCode(code))).toBe(shown);
  });
});

describe('white space and comments', () => {
  it('does not take a slash that starts no comment for one', () => {
    expect(error('[1 / 2]')).toMatchObject({
      code: 'unexpectedChar',
      offset: 3,
      found: '/',
      expected: 'commaOrBracket',
    });
    expect(error('/ */ 1')).toMatchObject({ code: 'unexpectedChar', offset: 0, found: '/' });
    expect(error('/')).toMatchObject({ code: 'unexpectedChar', offset: 0, found: '/' });
  });

  it('looks for the end of a block comment only after its opening', () => {
    expect(error('/*/ 1')).toMatchObject({ code: 'unterminatedComment', offset: 0 });
    expect(error('/* 1 *')).toMatchObject({ code: 'unterminatedComment', offset: 0 });
    expect(node('/**/ 1')).toMatchObject({ kind: 'number', raw: '1', start: 5 });
    expect(node('/***/ 1')).toMatchObject({ kind: 'number', start: 6 });
  });

  it('ends a line comment at any kind of line break, or at the end of the text', () => {
    for (const end of ['\n', '\r', LS, PS]) {
      expect(node(`// a${end}1`)).toMatchObject({ kind: 'number', start: 5 });
    }
    expect(error('// a')).toMatchObject({ code: 'empty' });
    expect(error('1 // a\n2')).toMatchObject({
      code: 'unexpectedChar',
      offset: 7,
      expected: 'end',
    });
  });

  it('reads white space and comments after an opening bracket and after a comma', () => {
    expect(node('{ }')).toMatchObject({ kind: 'object', members: [] });
    expect(node('[ ]')).toMatchObject({ kind: 'array', items: [] });
    expect(node('{ /* c */ }')).toMatchObject({ kind: 'object', members: [] });
    expect(node('{"a":1, }')).toMatchObject({ kind: 'object' });
    expect(node('{"a":1,\n}')).toMatchObject({ kind: 'object' });
    expect(node('{"a":1,/* c */}')).toMatchObject({ kind: 'object' });
    expect(node('[1, ]')).toMatchObject({ kind: 'array' });
    expect(node('[1,\n]')).toMatchObject({ kind: 'array' });
    expect(node('[1,/* c */]')).toMatchObject({ kind: 'array' });
    expect(node('{"a":1,  "b":2}')).toMatchObject({ kind: 'object' });
    for (const text of ['{"a":1, }', '[1, ]']) {
      const result = parseJson(text, { strict: false });
      expect(result.ok && result.features).toEqual(['trailingComma']);
      expect(error(text, true)).toMatchObject({ code: 'feature', feature: 'trailingComma' });
    }
  });
});

describe('words and numbers that cannot be written', () => {
  it.each([
    ['NaN', 'NaN'],
    ['Infinity', 'Infinity'],
  ])('says %s cannot be written, and what it waited for, except in strict mode', (text, word) => {
    expect(error(text)).toEqual({
      code: 'notRepresentable',
      offset: 0,
      line: 1,
      column: 1,
      found: word,
      expected: 'value',
    });
    expect(error(text, true)).toEqual({
      code: 'unexpectedChar',
      offset: 0,
      line: 1,
      column: 1,
      found: word,
      expected: 'value',
    });
  });

  it.each(['+Infinity', '-Infinity', '+NaN', '-NaN'])('names %s', (text) => {
    expect(error(text)).toEqual({
      code: 'notRepresentable',
      offset: 0,
      line: 1,
      column: 1,
      found: text,
    });
    expect(error(text, true)).toEqual({
      code: 'badNumber',
      offset: 0,
      line: 1,
      column: 1,
      found: text,
    });
  });

  it('shows at most 24 characters of a bad number', () => {
    for (const length of [23, 24, 25, 40]) {
      const token = `1${'x'.repeat(length - 1)}`;
      expect(error(token).found).toBe(token.slice(0, 24));
    }
  });

  it('reads a JSON5 number with an exponent of several digits', () => {
    expect(node('+1e10')).toMatchObject({ raw: '1e10' });
    expect(node('.5e10')).toMatchObject({ raw: '0.5e10' });
    expect(node('5.e+12')).toMatchObject({ raw: '5e+12' });
    expect(node('-.5E-120')).toMatchObject({ raw: '-0.5e-120' });
  });

  it('reads hexadecimal numbers whole and only whole', () => {
    expect(node('0x1F')).toMatchObject({ raw: '31' });
    expect(node('-0xff')).toMatchObject({ raw: '-255' });
    expect(node('+0X10')).toMatchObject({ raw: '16' });
    expect(error('0x1Fg')).toMatchObject({ code: 'badNumber', offset: 0, found: '0x1Fg' });
    expect(error('1.0x1F')).toMatchObject({ code: 'badNumber', offset: 0, found: '1.0x1F' });
    expect(error('-1x1F')).toMatchObject({ code: 'badNumber', found: '-1x1F' });
  });
});

describe('strings', () => {
  it('refuses a raw carriage return or line feed in a string, in either mode', () => {
    for (const text of ['"a\rb"', '"a\nb"', "'a\rb'", "'a\nb'"]) {
      expect(error(text)).toMatchObject({ code: 'controlChar', offset: 2 });
      // Strict JSON has no single quotes at all.
      if (text.startsWith('"')) {
        expect(error(text, true)).toMatchObject({ code: 'controlChar', offset: 2 });
      }
    }
    expect(error('"a\rb"').found).toBe('U+000D');
    expect(error('"a\nb"').found).toBe('U+000A');
  });

  it('allows another control character in JSON5 only', () => {
    expect(node('"a\tb"')).toMatchObject({ kind: 'string', value: 'a\tb' });
    expect(error('"a\tb"', true)).toMatchObject({ code: 'controlChar', found: 'U+0009' });
  });

  it('reports an unterminated string at its opening, in either mode', () => {
    for (const strict of [false, true]) {
      expect(error('"abc', strict)).toMatchObject({ code: 'unterminatedString', offset: 0 });
      expect(error('["abc', strict)).toMatchObject({ code: 'unterminatedString', offset: 1 });
      expect(error('"abc\\', strict)).toMatchObject({ code: 'unterminatedString', offset: 4 });
    }
  });

  it('continues a string over every kind of line break after a backslash', () => {
    for (const end of ['\n', LS, PS, '\r', '\r\n']) {
      expect(node(`'a\\${end}b'`)).toMatchObject({ kind: 'string', value: 'ab' });
    }
  });
});

describe('escapes of JSON5', () => {
  it('reads a two-digit hexadecimal escape and moves past exactly four characters', () => {
    expect(node("'a\\x41b'")).toMatchObject({ kind: 'string', value: 'aAb', end: 8 });
    expect(node("['\\x41', '\\x7e']")).toMatchObject({ items: [{ value: 'A' }, { value: '~' }] });
    expect(error("'\\x4'")).toMatchObject({ code: 'badUnicode', offset: 1 });
    expect(error("'\\x4g'")).toMatchObject({ code: 'badUnicode', offset: 1 });
    expect(error("'\\x'")).toMatchObject({ code: 'badUnicode', offset: 1 });
    expect(error("'\\x4")).toMatchObject({ code: 'badUnicode', offset: 1 });
    expect(error("'\\x41'", true)).toMatchObject({ code: 'feature', feature: 'singleQuote' });
    expect(error('"\\x41"', true)).toMatchObject({
      code: 'feature',
      feature: 'stringSyntax',
      offset: 1,
    });
  });

  it('reads a four-digit unicode escape in either mode, whole and only whole', () => {
    expect(node('"a\\u0041b"', true)).toMatchObject({ value: 'aAb', end: 10 });
    expect(error('"\\u004"', true)).toMatchObject({ code: 'badUnicode', offset: 1 });
    expect(error('"\\u004g"', true)).toMatchObject({ code: 'badUnicode', offset: 1 });
    expect(node('"\\u00411"', true)).toMatchObject({ value: 'A1' });
  });
});

describe('formatPath: numbers are indexes', () => {
  it('writes every number in brackets and every other segment as a name or a quoted string', () => {
    expect(formatPath([0, 12])).toBe('$[0][12]');
    expect(formatPath(['a', 0, 'b c', 1])).toBe('$.a[0]["b c"][1]');
    // Not a name, although the text of the number would pass for one.
    expect(formatPath([Number.NaN])).toBe('$[NaN]');
    expect(formatPath([Number.POSITIVE_INFINITY])).toBe('$[Infinity]');
    expect(formatPath(['NaN'])).toBe('$.NaN');
  });
});

describe('objects and keys', () => {
  it('says what it waited for when a key is missing', () => {
    expect(error('{')).toMatchObject({ code: 'unexpectedEnd', offset: 1, expected: 'keyOrBrace' });
    expect(error('{1}')).toMatchObject({
      code: 'unexpectedChar',
      offset: 1,
      found: '1',
      expected: 'keyOrBrace',
    });
    expect(error('{"a":1,')).toMatchObject({ code: 'unexpectedEnd', offset: 7, expected: 'key' });
    expect(error('{"a":1,2}')).toMatchObject({
      code: 'unexpectedChar',
      offset: 7,
      found: '2',
      expected: 'key',
    });
    expect(error('{"a":1, ,}')).toMatchObject({
      code: 'unexpectedChar',
      offset: 8,
      expected: 'key',
    });
    expect(error('{@}')).toMatchObject({
      code: 'unexpectedChar',
      found: '@',
      expected: 'keyOrBrace',
    });
  });

  it('reads unquoted keys of identifier characters, also beyond ASCII and at the end of the text', () => {
    expect(node('{a$_1: 1}')).toMatchObject({ members: [{ key: 'a$_1' }] });
    expect(node('{$: 1, _: 2}')).toMatchObject({ members: [{ key: '$' }, { key: '_' }] });
    const accented = String.fromCharCode(0xe9, 0xe8);
    expect(node(`{${accented}: 1}`)).toMatchObject({ members: [{ key: accented }] });
    const joined = `a${String.fromCharCode(0x200c)}b`;
    expect(node(`{${joined}: 1}`)).toMatchObject({ members: [{ key: joined }] });
    expect(error('{a')).toMatchObject({ code: 'unexpectedEnd', offset: 2, expected: 'colon' });
    expect(error('{a-b: 1}')).toMatchObject({
      code: 'unexpectedChar',
      offset: 2,
      expected: 'colon',
    });
    // A digit cannot start a key, but can follow its first character.
    expect(error('{1a: 1}')).toMatchObject({ code: 'unexpectedChar', expected: 'keyOrBrace' });
    expect(node('{a1: 1}')).toMatchObject({ members: [{ key: 'a1' }] });
    // A code point beyond the basic plane counts as one character.
    const astral = String.fromCodePoint(0x1d49c);
    expect(node(`{${astral}${astral}: 1}`)).toMatchObject({
      members: [{ key: `${astral}${astral}` }],
    });
  });

  it('refuses an unquoted key in strict mode at its first character', () => {
    expect(error('{ab: 1}', true)).toMatchObject({
      code: 'feature',
      feature: 'unquotedKey',
      offset: 1,
    });
  });
});

describe('what is not the reader own failure', () => {
  it('is passed on: a bug must not be reported as bad JSON', () => {
    const broken = Object.assign(new String('1'), {
      charAt: (): never => {
        throw new RangeError('boom');
      },
    }) as unknown as string;
    expect(() => parseJson(broken, { strict: false })).toThrow(new RangeError('boom'));
  });
});

describe('formatJson: sorting keys', () => {
  const textOf = (keys: readonly string[]): string =>
    `{${keys.map((key, at) => `${JSON.stringify(key)}:${String(at)}`).join(',')}}`;

  it('sorts by code unit and keeps equal keys in their order, for many equal keys', () => {
    let seed = 7;
    const next = (limit: number): number => {
      seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
      return seed % limit;
    };
    const alphabet = ['b', 'a', 'B', 'aa', 'a ', 'z', '', String.fromCharCode(0xe9)];
    for (const size of [2, 3, 5, 8, 30, 120, 400]) {
      const keys = Array.from({ length: size }, () => alphabet[next(alphabet.length)] ?? '');
      const expected = keys
        .map((key, at) => [key, at] as const)
        .sort((a, b) => (a[0] < b[0] ? -1 : a[0] > b[0] ? 1 : a[1] - b[1]))
        .map(([key, at]) => `${JSON.stringify(key)}:${String(at)}`)
        .join(',');
      expect(formatJson(node(textOf(keys)), { indent: 0, sortKeys: true }), String(size)).toBe(
        `{${expected}}`,
      );
    }
  });

  it('puts the first of two equal keys first', () => {
    expect(formatJson(node('{"a":1,"b":0,"a":2}'), { indent: 0, sortKeys: true })).toBe(
      '{"a":1,"a":2,"b":0}',
    );
    expect(formatJson(node('{"a":2,"a":1}'), { indent: 0, sortKeys: true })).toBe('{"a":2,"a":1}');
  });
});

describe('toValue: the properties it makes', () => {
  it('are plain data properties that can be changed and deleted, also for __proto__', () => {
    const value = toValue(node('{"a":1,"__proto__":{"x":1}}')) as Record<string, unknown>;
    for (const key of ['a', '__proto__']) {
      expect(Object.getOwnPropertyDescriptor(value, key), key).toMatchObject({
        writable: true,
        enumerable: true,
        configurable: true,
      });
    }
    expect(Object.getPrototypeOf(value)).toBe(Object.prototype);
  });
});

describe('paths: positions and segments', () => {
  const text = '{"a": 1, "b": [10, 20], "c": {"d": null}}';
  // Read in each test: what runs while the file loads makes Stryker run every test for each mutant (#381).
  const root = (): JsonNode => node(text);
  const at = (needle: string, shift = 0): number => text.indexOf(needle) + shift;

  it('reaches a value from its first to its last character and the offset right behind it', () => {
    // 10 is at 15..17: its path holds from the first digit to the comma behind it.
    expect(pathAt(root(), at('10'))).toEqual(['b', 0]);
    expect(pathAt(root(), at('10', 1))).toEqual(['b', 0]);
    expect(pathAt(root(), at('10', 2))).toEqual(['b', 0]);
    expect(pathAt(root(), at('20', 2))).toEqual(['b', 1]);
    expect(pathAt(root(), at('1,'))).toEqual(['a']);
    expect(pathAt(root(), at('1,', 1))).toEqual(['a']);
  });

  it('reaches a member from its key to the end of its value', () => {
    expect(pathAt(root(), at('"a"'))).toEqual(['a']);
    expect(pathAt(root(), at('"a"', 1))).toEqual(['a']);
    expect(pathAt(root(), at('"b"'))).toEqual(['b']);
    expect(pathAt(root(), at('"b"', 2))).toEqual(['b']);
    expect(pathAt(root(), at('"d"'))).toEqual(['c', 'd']);
    // Between two members it is the object that holds them.
    expect(pathAt(root(), at(', "b"', 1))).toEqual([]);
  });

  it('puts an offset on a key that holds an object or array at the member, not inside it', () => {
    const nested = node('{"k": [1, {"z": 2}]}');
    expect(pathAt(nested, 2)).toEqual(['k']);
    expect(pathAt(nested, 7)).toEqual(['k', 0]);
  });

  it('finds an item by number only in an array and a member by name only in an object', () => {
    const value = node('{"0": "x", "list": ["y"]}');
    expect(valueAt(value, [0])).toBeUndefined();
    expect(valueAt(value, ['0'])).toMatchObject({ kind: 'string', value: 'x' });
    expect(valueAt(value, ['list', 0])).toMatchObject({ kind: 'string', value: 'y' });
    expect(valueAt(value, ['list', '0'])).toBeUndefined();
    expect(valueAt(value, ['list', 1])).toBeUndefined();
    expect(valueAt(value, ['list', 0, 'x'])).toBeUndefined();
  });

  it('reads an index as one number of any length, from a dot or brackets', () => {
    expect(parsePath('a.10')).toEqual({ ok: true, segments: ['a', 10] });
    expect(parsePath('a[12]')).toEqual({ ok: true, segments: ['a', 12] });
    expect(parsePath('$[123456]')).toEqual({ ok: true, segments: [123456] });
    expect(parsePath('a.0.b')).toEqual({ ok: true, segments: ['a', 0, 'b'] });
    expect(parsePath('a.0[1]')).toEqual({ ok: true, segments: ['a', 0, 1] });
  });

  it('refuses what is neither a name nor an index, at the right place', () => {
    expect(parsePath('a.1a1')).toEqual({ ok: false, offset: 2 });
    expect(parsePath('a.1a')).toEqual({ ok: false, offset: 2 });
    expect(parsePath('a.a1x1')).toEqual({ ok: true, segments: ['a', 'a1x1'] });
    expect(parsePath('a.')).toEqual({ ok: false, offset: 2 });
    expect(parsePath('a[1a2]')).toEqual({ ok: false, offset: 2 });
    expect(parsePath('a[12a]')).toEqual({ ok: false, offset: 2 });
    expect(parsePath('a[a]')).toEqual({ ok: false, offset: 2 });
    expect(parsePath('a[]')).toEqual({ ok: false, offset: 2 });
    expect(parsePath('a[1')).toEqual({ ok: false, offset: 2 });
    expect(parsePath('a[12')).toEqual({ ok: false, offset: 2 });
    expect(parsePath('a[-1]')).toEqual({ ok: false, offset: 2 });
  });

  it('takes a bare name only at the very start', () => {
    expect(parsePath('a')).toEqual({ ok: true, segments: ['a'] });
    expect(parsePath('$a')).toEqual({ ok: false, offset: 1 });
    expect(parsePath('[0]a')).toEqual({ ok: false, offset: 3 });
    expect(parsePath('a.b c')).toEqual({ ok: false, offset: 3 });
    expect(parsePath('a.0b')).toEqual({ ok: false, offset: 2 });
    expect(parsePath('a.0 b')).toEqual({ ok: false, offset: 3 });
    expect(parsePath('a.b[0]c')).toEqual({ ok: false, offset: 6 });
  });

  it('reads a quoted name with escapes, and refuses one that is not closed', () => {
    expect(parsePath('["a b"]')).toEqual({ ok: true, segments: ['a b'] });
    expect(parsePath("['a b']")).toEqual({ ok: true, segments: ['a b'] });
    expect(parsePath('["a\\"b"]')).toEqual({ ok: true, segments: ['a"b'] });
    expect(parsePath('["a\\nb\\tc\\\\d"]')).toEqual({ ok: true, segments: ['a\nb\tc\\d'] });
    expect(parsePath('["a"')).toEqual({ ok: false, offset: 1 });
    expect(parsePath('["a')).toEqual({ ok: false, offset: 1 });
    expect(parsePath('["a\\')).toEqual({ ok: false, offset: 1 });
    expect(parsePath('["a"x]')).toEqual({ ok: false, offset: 1 });
    expect(parsePath('[""]')).toEqual({ ok: true, segments: [''] });
  });
});

describe('the texts of the reader errors', () => {
  const expectedTexts: readonly (readonly [JsonExpected, string])[] = [
    ['value', 'a value'],
    ['valueOrBracket', 'a value or the closing bracket'],
    ['key', 'a key in quotes'],
    ['keyOrBrace', 'a key in quotes or the closing brace'],
    ['colon', 'a colon'],
    ['commaOrBracket', 'a comma or the closing bracket'],
    ['commaOrBrace', 'a comma or the closing brace'],
    ['end', 'the end of the text'],
  ];
  const featureTexts: readonly (readonly [JsonFeature, string])[] = [
    ['comment', 'comments'],
    ['trailingComma', 'trailing commas'],
    ['singleQuote', 'single-quoted strings'],
    ['unquotedKey', 'keys without quotes'],
    ['number', 'JSON5 numbers (such as +1, .5 or 0x1F)'],
    ['stringSyntax', 'JSON5 string syntax (such as x escapes or line continuations)'],
    ['whitespace', 'unusual white space'],
  ];

  it.each(expectedTexts)('says what it waited for: %s', (expected, text) => {
    expect(jsonProblemText({ code: 'unexpectedEnd', expected })).toBe(
      `The text ends too early. Expected ${text}.`,
    );
  });

  it.each(featureTexts)('names the feature strict JSON refuses: %s', (feature, text) => {
    expect(jsonProblemText({ code: 'feature', feature })).toBe(
      `Strict JSON does not allow ${text}.`,
    );
  });

  it('names comments when an error does not say which feature', () => {
    expect(jsonProblemText({ code: 'feature' })).toBe('Strict JSON does not allow comments.');
  });

  it('lists features with "and", in the language of the page', () => {
    expect(featureList(['comment'])).toBe('comments');
    expect(featureList(['comment', 'trailingComma'])).toBe('comments and trailing commas');
    expect(featureList(['comment', 'trailingComma', 'unquotedKey'])).toBe(
      'comments, trailing commas, and keys without quotes',
    );
    i18n.setLocale('de');
    expect(featureList(['comment', 'trailingComma'])).toMatch(/ und /);
  });
});
