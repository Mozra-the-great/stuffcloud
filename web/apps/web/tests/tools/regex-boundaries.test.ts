import { describe, expect, it } from 'vitest';
import { explainPattern, type ExplainItem } from '../../src/tools/regex/explain.ts';
import { findMatches, isInput } from '../../src/tools/regex/match.ts';
import { EXPLAIN_KEYS, FLAG_KEYS } from '../../src/tools/regex/messages.ts';
import { talkToWorker } from '../worker-entry.ts';

// What the other regex tests leave open (issue #162, StrykerJS survivors): the exact items of every
// escape and group at a position that is not the start, patterns the browser would reject (the
// reader never throws), the edges of the v-mode class scan, the guard on the worker input, an empty
// match on U+FFFF, the message keys and `worker.ts` run as a worker.

/** A backslash, for what would otherwise be read as a character escape of this very file. */
const BS = String.fromCharCode(92);

/** `depth:key:source` of every item, which pins the order, the nesting and the text read. */
function trace(pattern: string, flags = ''): string[] {
  return explainPattern(pattern, flags).map(
    (item) => `${String(item.depth)}:${item.key}:${item.source}`,
  );
}

function first(pattern: string, flags = ''): ExplainItem {
  const item = explainPattern(pattern, flags)[0];
  if (item === undefined) {
    throw new Error('no item');
  }
  return item;
}

describe('escapes in the middle of a pattern', () => {
  it('keeps a lone trailing backslash as text, with the text before it', () => {
    expect(explainPattern('\\', '')).toEqual([
      { depth: 0, source: '\\', key: 'literal', params: { text: '\\' }, lazy: false },
    ]);
    expect(explainPattern('ab\\', '')).toEqual([
      { depth: 0, source: 'ab\\', key: 'literal', params: { text: 'ab\\' }, lazy: false },
    ]);
  });

  it('reads \\x only with exactly two hex digits', () => {
    expect(trace(String.raw`ab\x41cdefg`)).toEqual([
      '0:literal:ab',
      '0:codePoint:\\x41',
      '0:literal:cdefg',
    ]);
    expect(explainPattern(String.raw`ab\x41`, '')[1]?.params).toEqual({ code: '0041' });
    // One digit left, or a digit that is none: the escape is the letter x.
    expect(trace(String.raw`\x4`)).toEqual([String.raw`0:literal:\x4`]);
    expect(first(String.raw`\x4`).params).toEqual({ text: 'x4' });
    expect(first(String.raw`\x4g`).params).toEqual({ text: 'x4g' });
    expect(first(String.raw`\xg1`).params).toEqual({ text: 'xg1' });
    expect(first(String.raw`\x1g`).params).toEqual({ text: 'x1g' });
    expect(first(String.raw`\xzz`).params).toEqual({ text: 'xzz' });
  });

  it('reads \\u with four hex digits and \\u{...} only with the u or v flag', () => {
    expect(trace(`ab${BS}u0041cd`)).toEqual([
      '0:literal:ab',
      '0:codePoint:\\u0041',
      '0:literal:cd',
    ]);
    expect(explainPattern(`ab${BS}u0041`, '')[1]?.params).toEqual({ code: '0041' });
    expect(explainPattern(String.raw`ab\u{1F600}cd`, 'u').map((item) => item.params)).toEqual([
      { text: 'ab' },
      { code: '1F600' },
      { text: 'cd' },
    ]);
    expect(trace(String.raw`ab\u{41}cd`, 'v')).toEqual([
      '0:literal:ab',
      '0:codePoint:\\u{41}',
      '0:literal:cd',
    ]);
  });

  it('does not read \\u{...} from a brace that closes before the escape', () => {
    // A `}` in the 3 characters before the escape must not be taken for its end.
    expect(trace(String.raw`}}}\u{41}`, 'u')).toEqual(['0:literal:}}}', '0:codePoint:\\u{41}']);
  });

  it('reads an unclosed or invalid \\u{...} as text', () => {
    expect(explainPattern(String.raw`\u{41`, 'u')).toEqual([
      {
        depth: 0,
        source: String.raw`\u{41`,
        key: 'literal',
        params: { text: 'u{41' },
        lazy: false,
      },
    ]);
    expect(first(String.raw`\u{zz}`, 'u').params).toEqual({ text: 'u{zz}' });
    expect(first(String.raw`\u{}`, 'u').params).toEqual({ text: 'u{}' });
    expect(first(String.raw`\u{4g}`, 'u').params).toEqual({ text: 'u{4g}' });
    expect(first(String.raw`\u{g4}`, 'u').params).toEqual({ text: 'u{g4}' });
  });

  it('does not read the four digits after a \\u that has no brace from a brace further on', () => {
    expect(first(`${BS}u0041}`, 'u').params).toEqual({ code: '0041' });
    expect(trace(`${BS}u0041}`, 'u')).toEqual(['0:codePoint:\\u0041', '0:literal:}']);
  });

  it('does not take an unknown escape for \\u', () => {
    expect(explainPattern(String.raw`\q0041`, '')).toEqual([
      {
        depth: 0,
        source: String.raw`\q0041`,
        key: 'literal',
        params: { text: 'q0041' },
        lazy: false,
      },
    ]);
    expect(first(String.raw`\u00`).params).toEqual({ text: 'u00' });
    expect(first(String.raw`\u004g`).params).toEqual({ text: 'u004g' });
  });

  it('reads \\c with a letter, in the middle of a pattern too', () => {
    expect(trace(String.raw`ab\cJcd`)).toEqual(['0:literal:ab', '0:control:\\cJ', '0:literal:cd']);
    expect(explainPattern(String.raw`ab\cj`, '')[1]?.params).toEqual({ letter: 'J' });
  });

  it('reads \\c without a letter as text', () => {
    expect(explainPattern(String.raw`\c`, '')).toEqual([
      { depth: 0, source: String.raw`\c`, key: 'literal', params: { text: 'c' }, lazy: false },
    ]);
    expect(first(String.raw`\c1`).params).toEqual({ text: 'c1' });
  });

  it('reads \\p{...} only with u or v, a brace and a closing brace', () => {
    expect(trace(String.raw`ab\p{L}cd`, 'u')).toEqual([
      '0:literal:ab',
      '0:property:\\p{L}',
      '0:literal:cd',
    ]);
    expect(explainPattern(String.raw`ab\P{Lu}`, 'v')[1]).toMatchObject({
      key: 'notProperty',
      source: String.raw`\P{Lu}`,
      params: { property: 'Lu' },
    });
    expect(first(String.raw`\p{L}`).params).toEqual({ text: 'p{L}' });
    expect(first(String.raw`\q{L}`, 'u').params).toEqual({ text: 'q{L}' });
    expect(first(String.raw`\pLx}`, 'u').params).toEqual({ text: 'pLx}' });
    expect(first(String.raw`\p{L`, 'u').params).toEqual({ text: 'p{L' });
    expect(first(String.raw`\p`, 'u').params).toEqual({ text: 'p' });
  });

  it('reads \\k<name> only outside a class and with a closing bracket', () => {
    expect(trace(String.raw`ab\k<n>cd`)).toEqual([
      '0:literal:ab',
      '0:namedBackReference:\\k<n>',
      '0:literal:cd',
    ]);
    expect(explainPattern(String.raw`\k<name>`, '')[0]?.params).toEqual({ name: 'name' });
    expect(first(String.raw`\q<n>`).params).toEqual({ text: 'q<n>' });
    expect(first(String.raw`\kn>`).params).toEqual({ text: 'kn>' });
    expect(first(String.raw`\k<n`).params).toEqual({ text: 'k<n' });
    expect(first(String.raw`\k`).params).toEqual({ text: 'k' });
    expect(trace(String.raw`[\k<n>]`)).toEqual([
      String.raw`0:classStart:[\k<n>]`,
      '1:literal:\\k',
      '1:literal:<',
      '1:literal:n',
      '1:literal:>',
    ]);
  });

  it('puts the text before an escape, a class and a dot into a part of its own, in order', () => {
    expect(trace(String.raw`ab\dcd`)).toEqual(['0:literal:ab', '0:digit:\\d', '0:literal:cd']);
    expect(trace('ab[c]d')).toEqual([
      '0:literal:ab',
      '0:classStart:[c]',
      '1:literal:c',
      '0:literal:d',
    ]);
    expect(trace('ab.cd')).toEqual(['0:literal:ab', '0:any:.', '0:literal:cd']);
    expect(trace('ab|cd')).toEqual(['0:literal:ab', '0:alternation:|', '0:literal:cd']);
    expect(explainPattern('a|b', '')[1]).toEqual({
      depth: 0,
      source: '|',
      key: 'alternation',
      params: {},
      lazy: false,
    });
  });

  it('reads the digits of a back-reference up to the first other character', () => {
    expect(trace(String.raw`(a)\12b`)).toEqual([
      '0:group:(',
      '1:literal:a',
      '0:backReference:\\12',
      '0:literal:b',
    ]);
    expect(trace(String.raw`\1`)).toEqual(['0:backReference:\\1']);
    expect(trace(String.raw`\00`)).toEqual([String.raw`0:literal:\00`]);
    expect(trace(String.raw`\0`)).toEqual([String.raw`0:nul:\0`]);
    expect(trace(String.raw`\0a`)).toEqual(['0:nul:\\0', '0:literal:a']);
  });
});

describe('groups at the end of a pattern', () => {
  it('reads the look-behinds and tells them from a named group', () => {
    expect(trace('(?<=a)')).toEqual(['0:lookbehind:(?<=', '1:literal:a']);
    expect(trace('(?<!a)')).toEqual(['0:notLookbehind:(?<!', '1:literal:a']);
    expect(trace('(?<=')).toEqual(['0:lookbehind:(?<=']);
    expect(trace('(?<!')).toEqual(['0:notLookbehind:(?<!']);
    expect(trace('x(?<n>a)')).toEqual(['0:literal:x', '0:groupNamed:(?<n>', '1:literal:a']);
  });

  it('keeps the name of a named group and counts it', () => {
    expect(explainPattern('(?<abc>x)(y)', '').map((item) => item.params)).toEqual([
      { n: 1, name: 'abc' },
      { text: 'x' },
      { n: 2 },
      { text: 'y' },
    ]);
  });

  it('reads a named group that is never closed', () => {
    expect(explainPattern('(?<abc', '')).toEqual([
      { depth: 0, source: '(?<', key: 'groupNamed', params: { n: 1, name: '' }, lazy: false },
      { depth: 1, source: 'abc', key: 'literal', params: { text: 'abc' }, lazy: false },
    ]);
    expect(trace('ab(?<c')).toEqual(['0:literal:ab', '0:groupNamed:(?<', '1:literal:c']);
  });

  it('reads the modifiers of a group', () => {
    expect(explainPattern('(?im-s:a)', '')[0]).toEqual({
      depth: 0,
      source: '(?im-s:',
      key: 'modifiers',
      params: { modifiers: 'im-s' },
      lazy: false,
    });
    expect(explainPattern('x(?i:a)', '')[1]).toMatchObject({
      source: '(?i:',
      params: { modifiers: 'i' },
    });
  });

  it('reads a modifier group without a colon as an empty one', () => {
    expect(explainPattern('(?i)', '')[0]).toEqual({
      depth: 0,
      source: '(?',
      key: 'modifiers',
      params: { modifiers: '' },
      lazy: false,
    });
    expect(trace('ab(?i)')).toEqual(['0:literal:ab', '0:modifiers:(?', '1:literal:i']);
  });
});

describe('braces and quantifiers', () => {
  it('reads a repetition only where the brace starts it', () => {
    expect(trace('a{x}{3}')).toEqual(['0:literal:a{x', '0:literal:}', '0:exactly:{3}']);
    expect(explainPattern('a{x}{3}', '').map((item) => item.key)).toEqual([
      'literal',
      'literal',
      'exactly',
    ]);
    expect(explainPattern('a{x}{3}', '').map((item) => item.source)).toEqual(['a{x', '}', '{3}']);
    expect(explainPattern('ab{2,3}c', '').map((item) => item.source)).toEqual([
      'a',
      'b',
      '{2,3}',
      'c',
    ]);
  });

  it('knows only the hex digits in a code point', () => {
    expect(first(String.raw`\x0g`).key).toBe('literal');
    expect(first(String.raw`\x0G`).key).toBe('literal');
    expect(first(String.raw`\xaF`).key).toBe('codePoint');
  });
});

describe('character classes', () => {
  it('gives the text of every character of a class', () => {
    expect(explainPattern('[ab]', '').map((item) => item.params)).toEqual([
      {},
      { text: 'a' },
      { text: 'b' },
    ]);
    expect(explainPattern(String.raw`[\.]`, '').map((item) => item.params)).toEqual([
      {},
      { text: '.' },
    ]);
  });

  it('keeps a class that is never closed', () => {
    expect(trace('[abc')).toEqual([
      '0:classStart:[abc',
      '1:literal:a',
      '1:literal:b',
      '1:literal:c',
    ]);
    expect(trace('x[abc')).toEqual([
      '0:literal:x',
      '0:classStart:[abc',
      '1:literal:a',
      '1:literal:b',
      '1:literal:c',
    ]);
    expect(trace('[abc', 'v')).toEqual([
      '0:classStart:[abc',
      '1:literal:a',
      '1:literal:b',
      '1:literal:c',
    ]);
    expect(trace('[')).toEqual(['0:classEmpty:[']);
  });

  it('does not make a range of a class escape, wherever the dash is', () => {
    expect(trace(String.raw`[\d-z]`)).toEqual([
      String.raw`0:classStart:[\d-z]`,
      '1:digit:\\d',
      '1:literal:-',
      '1:literal:z',
    ]);
    expect(explainPattern('[a-z]', '')[1]).toMatchObject({
      key: 'classRange',
      source: 'a-z',
      params: { from: 'a', to: 'z' },
    });
  });

  it('shows a set as one part only for the v flag and only for a nesting, \\q or an operator', () => {
    // Without v none of these is a set.
    expect(explainPattern(String.raw`[\q]`, '')[0]?.key).toBe('classStart');
    expect(explainPattern('[a&&b]', '')[0]?.key).toBe('classStart');
    expect(explainPattern('[a--b]', '')[0]?.key).toBe('classStart');
    expect(explainPattern('[[a]]', '')[0]?.key).toBe('classStart');
    // With v the operators and the nesting make a set.
    expect(explainPattern('[a&&b]', 'v')).toEqual([
      { depth: 0, source: '[a&&b]', key: 'classSet', params: {}, lazy: false },
    ]);
    expect(explainPattern('[a--b]', 'v')[0]?.key).toBe('classSet');
    expect(explainPattern('[[a]]', 'v')[0]?.key).toBe('classSet');
    expect(explainPattern(String.raw`[\q{a}]`, 'v')[0]?.key).toBe('classSet');
    // A single & or -, another doubled character, an escape that is not \q and an escaped & do not.
    expect(explainPattern('[a&b]', 'v')[0]?.key).toBe('classStart');
    expect(explainPattern('[a-b]', 'v')[0]?.key).toBe('classStart');
    expect(explainPattern('[a%%b]', 'v')[0]?.key).toBe('classStart');
    expect(explainPattern('[a||b]', 'v')[0]?.key).toBe('classStart');
    expect(explainPattern(String.raw`[\b]`, 'v')[0]?.key).toBe('classStart');
    expect(explainPattern(String.raw`[\&&b]`, 'v')[0]?.key).toBe('classStart');
    expect(explainPattern(String.raw`[a\--b]`, 'v')[0]?.key).toBe('classStart');
    expect(explainPattern('[a&-b]', 'v')[0]?.key).toBe('classStart');
    expect(explainPattern('[a-&b]', 'v')[0]?.key).toBe('classStart');
  });

  it('ends a set at its matching bracket, with the text after it', () => {
    expect(trace('[[a]&&[b]]c', 'v')).toEqual(['0:classSet:[[a]&&[b]]', '0:literal:c']);
    expect(trace('[a&&b', 'v')).toEqual(['0:classSet:[a&&b']);
  });
});

describe('isInput', () => {
  const valid = { pattern: 'a', flags: 'g', text: 'b', maxMatches: 1 };

  it('accepts exactly the shape of the input', () => {
    expect(isInput(valid)).toBe(true);
    expect(isInput({ ...valid, maxMatches: 1000 })).toBe(true);
  });

  it('accepts a limit of one and nothing below', () => {
    expect(isInput({ ...valid, maxMatches: 1 })).toBe(true);
    expect(isInput({ ...valid, maxMatches: 0 })).toBe(false);
    expect(isInput({ ...valid, maxMatches: -1 })).toBe(false);
    expect(isInput({ ...valid, maxMatches: 1.5 })).toBe(false);
    expect(isInput({ ...valid, maxMatches: Number.MAX_SAFE_INTEGER + 1 })).toBe(false);
    expect(isInput({ ...valid, maxMatches: '1' })).toBe(false);
  });

  it('rejects what is no object, and an object that misses or mistypes a field', () => {
    expect(isInput(null)).toBe(false);
    expect(isInput('text')).toBe(false);
    expect(isInput(1)).toBe(false);
    expect(isInput(undefined)).toBe(false);
    // A function with the right properties is no object either.
    expect(isInput(Object.assign(() => undefined, valid))).toBe(false);
    for (const field of Object.keys(valid)) {
      const rest = Object.fromEntries(Object.entries(valid).filter(([key]) => key !== field));
      expect(isInput(rest)).toBe(false);
    }
    expect(isInput({ ...valid, pattern: 1 })).toBe(false);
    expect(isInput({ ...valid, flags: 1 })).toBe(false);
    expect(isInput({ ...valid, text: 1 })).toBe(false);
  });
});

describe('an empty match on U+FFFF', () => {
  it('steps one code unit over a character that is no surrogate pair', () => {
    const output = findMatches({
      pattern: '',
      flags: 'gu',
      text: `${String.fromCodePoint(0xffff)}a`,
      maxMatches: 10,
    });
    expect(output.matches.map((match) => match.index)).toEqual([0, 1, 2]);
  });

  it('steps two code units over a character outside the BMP and one over the others', () => {
    const text = `${String.fromCodePoint(0x10000)}a${String.fromCodePoint(0xfffe)}`;
    const output = findMatches({ pattern: '', flags: 'gu', text, maxMatches: 10 });
    expect(output.matches.map((match) => match.index)).toEqual([0, 2, 3, 4]);
    const plain = findMatches({ pattern: '', flags: 'g', text: '\u{10000}', maxMatches: 10 });
    expect(plain.matches.map((match) => match.index)).toEqual([0, 1, 2]);
  });
});

describe('the message keys', () => {
  it('names every explanation part after its own key', () => {
    const keys = Object.keys(EXPLAIN_KEYS);
    expect(keys).toHaveLength(49);
    for (const key of keys) {
      expect(EXPLAIN_KEYS[key as keyof typeof EXPLAIN_KEYS]).toBe(`regex.explain.${key}`);
    }
  });

  it('names every flag after its own letter, in the order of the page', () => {
    expect(Object.keys(FLAG_KEYS)).toEqual(['g', 'i', 'm', 's', 'u', 'v', 'y']);
    for (const flag of Object.keys(FLAG_KEYS)) {
      expect(FLAG_KEYS[flag as keyof typeof FLAG_KEYS]).toBe(`regex.flag.${flag}`);
    }
  });
});

describe('worker.ts', () => {
  it('matches in the worker and refuses input that has the wrong shape', async () => {
    const input = { pattern: 'a', flags: 'g', text: 'aXa', maxMatches: 5 };
    const replies = await talkToWorker(
      () => import('../../src/tools/regex/worker.ts'),
      [
        { type: 'run', id: 1, input },
        { type: 'run', id: 2, input: { ...input, maxMatches: 0 } },
      ],
    );
    const answer = (id: number): unknown =>
      replies.find(
        (message) =>
          (message as { id: number; type: string }).id === id &&
          (message as { type: string }).type !== 'progress',
      );
    expect(answer(1)).toMatchObject({
      type: 'result',
      id: 1,
      output: { truncated: false, matches: [{ index: 0 }, { index: 2 }] },
    });
    expect(answer(2)).toEqual({
      type: 'error',
      id: 2,
      message: 'the worker received input it cannot work with',
    });
  });
});
