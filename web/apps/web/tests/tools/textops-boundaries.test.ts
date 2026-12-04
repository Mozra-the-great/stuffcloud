import { describe, expect, it } from 'vitest';
import { CASE_STYLES, convertCase, wordsOf, type CaseStyle } from '../../src/tools/textops/case.ts';
import { countText } from '../../src/tools/textops/count.ts';
import {
  dedupeLines,
  numberLines,
  trimLines,
  type TrimMode,
} from '../../src/tools/textops/lines.ts';
import { replaceText } from '../../src/tools/textops/replace.ts';
import { slugify } from '../../src/tools/textops/slug.ts';
import { isInput, type Input } from '../../src/tools/textops/task.ts';
import { talkToWorker } from '../worker-entry.ts';

// What the other textops tests leave open (issue #162, StrykerJS survivors): carriage returns in every
// case style, runs of digits and sentence starts, the characters the counters see as one, the
// white space of the line operations, the letters with their own transliteration, text that
// no pattern matches, the guard on the worker input and `worker.ts` run as a worker.

describe('case conversion keeps a carriage return where it was', () => {
  it.each<[CaseStyle, string]>([
    ['upper', 'FOO BAR\r\nBAZ\r\n'],
    ['lower', 'foo bar\r\nbaz\r\n'],
    ['title', 'Foo Bar\r\nBaz\r\n'],
    ['sentence', 'Foo bar\r\nBaz\r\n'],
    ['camel', 'fooBar\r\nbaz\r\n'],
    ['pascal', 'FooBar\r\nBaz\r\n'],
    ['snake', 'foo_bar\r\nbaz\r\n'],
    ['kebab', 'foo-bar\r\nbaz\r\n'],
    ['constant', 'FOO_BAR\r\nBAZ\r\n'],
  ])('%s', (style, expected) => {
    expect(convertCase('foo bar\r\nBAZ\r\n', style)).toBe(expected);
  });

  it('does not add one to a line that had none', () => {
    expect(convertCase('a\nb\r\nc', 'upper')).toBe('A\nB\r\nC');
  });
});

describe('words', () => {
  it('a run of digits is one word, not one word per digit', () => {
    expect(wordsOf('abc123def')).toEqual(['abc', '123', 'def']);
    expect(convertCase('abc123def', 'snake')).toBe('abc_123_def');
    expect(convertCase('a12b', 'kebab')).toBe('a-12-b');
  });
});

describe('sentence case', () => {
  it.each([
    ['hello.  world', 'Hello.  World'],
    ['hello. world', 'Hello. World'],
    ['what?!   NEXT', 'What?!   Next'],
    ['one…  two', 'One…  Two'],
    ['12abc', '12Abc'],
    ['  --  x', '  --  X'],
    ['"quoted" text', '"Quoted" text'],
    ['123', '123'],
    ['', ''],
    ['. . .', '. . .'],
    ['ÄRGER. ÖL', 'Ärger. Öl'],
  ])('%j gives %j', (line, expected) => {
    expect(convertCase(line, 'sentence')).toBe(expected);
  });
});

describe('the counters', () => {
  it('count a space with a mark behind it as a character that is not a space', () => {
    // One grapheme: a space and a combining acute accent. It is shown, so it is not a space.
    const counts = countText(' \u0301');
    expect(counts.characters).toBe(1);
    expect(counts.charactersWithoutSpaces).toBe(1);
  });

  it('count a prepended mark in front of a space as a character that is not a space', () => {
    // One grapheme: ARABIC NUMBER SIGN (a prepended character) and a space.
    const counts = countText('\u0600 ');
    expect(counts.characters).toBe(1);
    expect(counts.charactersWithoutSpaces).toBe(1);
  });

  it('count a grapheme of white space only as a space', () => {
    expect(countText('a\r\nb')).toMatchObject({ characters: 3, charactersWithoutSpaces: 2 });
    expect(countText('a \t b')).toMatchObject({ characters: 5, charactersWithoutSpaces: 2 });
  });

  it.each([
    ['', 0],
    ['a', 1],
    ['a\nb', 2],
    ['a\r\nb', 2],
    ['a\n', 1],
    ['a\r\n', 1],
    ['\n', 1],
    ['a\n\n', 2],
    ['a\nb\nc', 3],
  ])('count the lines of %j: %i', (text, lines) => {
    expect(countText(text).lines).toBe(lines);
  });

  it.each([
    ['', 0],
    ['   ', 0],
    ['\n\n', 0],
    ['   \n\nabc', 1],
    ['abc\n\n   ', 1],
    ['a\n \n b', 2],
    ['a\n\t\n\tb', 2],
    ['a\r\n\r\nb', 2],
    ['a\nb', 1],
    ['a\n\n\n\nb', 2],
  ])('count the paragraphs of %j: %i', (text, paragraphs) => {
    expect(countText(text).paragraphs).toBe(paragraphs);
  });
});

describe('dedupe', () => {
  const off = { ignoreCase: false, ignoreWhitespace: false };

  it('joins the words of a line with one space when it ignores white space', () => {
    const result = dedupeLines('a b\nab\na  b\n a\tb ', { ...off, ignoreWhitespace: true });
    expect(result).toEqual({ text: 'a b\nab', removed: 2 });
  });

  it('compares the lower-case form when it ignores case', () => {
    // `ß` stays `ß` in lower case but becomes `SS` in upper case: they are different lines.
    expect(dedupeLines('ß\nSS\nss', { ...off, ignoreCase: true })).toEqual({
      text: 'ß\nSS',
      removed: 1,
    });
    expect(dedupeLines('a\nA', { ...off, ignoreCase: true })).toEqual({ text: 'a', removed: 1 });
  });

  it('does not touch white space without the option, and case without its option', () => {
    expect(dedupeLines('a b\na  b\nA b', off)).toEqual({ text: 'a b\na  b\nA b', removed: 0 });
  });
});

describe('trim', () => {
  const modes: readonly TrimMode[] = ['both', 'start', 'end'];

  it.each(modes)(
    'mode %s drops the lines that hold white space only, and only on request',
    (mode) => {
      const text = 'a\n   \n\t\nb \n';
      const options = { mode, collapse: false };
      expect(trimLines(text, { ...options, removeEmptyLines: true })).toBe(
        { both: 'a\nb\n', start: 'a\nb \n', end: 'a\nb\n' }[mode],
      );
      expect(trimLines(text, { ...options, removeEmptyLines: false })).toBe(
        { both: 'a\n\n\nb\n', start: 'a\n\n\nb \n', end: 'a\n\n\nb\n' }[mode],
      );
    },
  );
});

describe('number', () => {
  it('pads to the width of the last number, not of a number past it', () => {
    const options = { separator: ': ', pad: true };
    expect(numberLines('a\nb\nc', { ...options, start: 7 })).toBe('7: a\n8: b\n9: c');
    expect(numberLines('a\nb\nc', { ...options, start: 8 })).toBe(' 8: a\n 9: b\n10: c');
    expect(numberLines('a\nb\nc', { ...options, start: -1 })).toBe('-1: a\n 0: b\n 1: c');
    expect(numberLines('a\nb', { ...options, start: 99 })).toBe(' 99: a\n100: b');
  });
});

describe('slug', () => {
  const dash = { separator: '-', asciiOnly: false, germanUmlauts: false } as const;

  it.each([
    ['ð', 'd'],
    ['þ', 'th'],
    ['ı', 'i'],
    ['ħ', 'h'],
    ['ß', 'ss'],
    ['æ', 'ae'],
    ['œ', 'oe'],
    ['ø', 'o'],
    ['đ', 'd'],
    ['ł', 'l'],
  ])('writes %s as %s', (letter, expected) => {
    expect(slugify(letter, dash)).toBe(expected);
    expect(slugify(letter, { ...dash, asciiOnly: true })).toBe(expected);
  });

  it('takes off every accent of a letter, also two on one letter', () => {
    // NFKD gives `e`, circumflex, acute: both marks follow a Latin letter.
    expect(slugify('\u1ebf', dash)).toBe('e');
    expect(slugify('\u1ebf', { ...dash, asciiOnly: true })).toBe('e');
  });
});

describe('replace', () => {
  it('counts no match of a pattern as 0 and leaves the text alone', () => {
    const options = {
      find: 'x+',
      replacement: 'y',
      regex: true,
      ignoreCase: false,
      wholeWord: false,
    };
    expect(replaceText('abc', options)).toEqual({ ok: true, text: 'abc', count: 0 });
    expect(replaceText('abxxc', { ...options, find: 'x+' })).toEqual({
      ok: true,
      text: 'abyc',
      count: 1,
    });
  });
});

/** A request of each operation that the guard accepts. */
const VALID: readonly (readonly [string, Record<string, unknown>])[] = [
  ['case', { operation: 'case', style: 'upper' }],
  ['sort', { operation: 'sort', descending: false, ignoreCase: true, numeric: true, locale: 'de' }],
  ['dedupe', { operation: 'dedupe', ignoreCase: true, ignoreWhitespace: false }],
  ['trim', { operation: 'trim', mode: 'both', removeEmptyLines: false, collapse: true }],
  ['number', { operation: 'number', start: 1, separator: '. ', pad: true }],
  [
    'replace',
    {
      operation: 'replace',
      find: 'a',
      replacement: 'b',
      regex: false,
      ignoreCase: true,
      wholeWord: false,
    },
  ],
  ['slug', { operation: 'slug', separator: '-', asciiOnly: true, germanUmlauts: false }],
];

const WRONG: readonly unknown[] = [undefined, null, 0, 1, 1.5, '', 'x', true, false, [], {}];

describe('isInput', () => {
  it.each(VALID)('accepts a %s request and rejects every field of the wrong type', (_, request) => {
    expect(isInput({ text: 'a', request })).toBe(true);
    for (const [key, value] of Object.entries(request)) {
      if (key === 'operation') {
        continue;
      }
      for (const wrong of WRONG) {
        if (typeof wrong === typeof value && wrong !== null && !Array.isArray(wrong)) {
          continue;
        }
        const copy: Record<string, unknown> = { ...request, [key]: wrong };
        expect(isInput({ text: 'a', request: copy }), `${key} = ${JSON.stringify(wrong)}`).toBe(
          false,
        );
      }
      const missing = Object.fromEntries(Object.entries(request).filter(([name]) => name !== key));
      expect(isInput({ text: 'a', request: missing }), `${key} missing`).toBe(false);
    }
  });

  it('accepts no request, and refuses a text that is not text and an unknown operation', () => {
    expect(isInput({ text: '', request: null })).toBe(true);
    expect(isInput({ text: 1, request: null })).toBe(false);
    expect(isInput({ request: null })).toBe(false);
    expect(isInput({ text: 'a' })).toBe(false);
    expect(isInput({ text: 'a', request: { operation: 'bogus' } })).toBe(false);
    expect(isInput({ text: 'a', request: 'case' })).toBe(false);
    expect(isInput({ text: 'a', request: {} })).toBe(false);
    expect(isInput(null)).toBe(false);
    expect(isInput('x')).toBe(false);
  });

  it('accepts every case style and nothing else', () => {
    for (const style of CASE_STYLES) {
      expect(isInput({ text: 'a', request: { operation: 'case', style } })).toBe(true);
    }
    for (const style of ['', 'Upper', 'UPPER', 'bogus', 1, null, undefined]) {
      expect(isInput({ text: 'a', request: { operation: 'case', style } })).toBe(false);
    }
  });

  it('accepts every trim mode and nothing else', () => {
    const request = { operation: 'trim', removeEmptyLines: false, collapse: false };
    for (const mode of ['both', 'start', 'end']) {
      expect(isInput({ text: 'a', request: { ...request, mode } })).toBe(true);
    }
    for (const mode of ['', 'Both', 'left', 'bogus', 1, null, undefined]) {
      expect(isInput({ text: 'a', request: { ...request, mode } })).toBe(false);
    }
  });

  it('accepts a slug separator of - or _ only', () => {
    const request = { operation: 'slug', asciiOnly: false, germanUmlauts: false };
    for (const separator of ['-', '_']) {
      expect(isInput({ text: 'a', request: { ...request, separator } })).toBe(true);
    }
    for (const separator of ['', '+', '--', ' ', 'dash', 1, null, undefined]) {
      expect(isInput({ text: 'a', request: { ...request, separator } })).toBe(false);
    }
  });

  it('accepts a start that is a safe integer, and any separator text', () => {
    const request = { operation: 'number', separator: '', pad: false };
    for (const start of [0, 1, -1, 1_000_000_000, Number.MAX_SAFE_INTEGER]) {
      expect(isInput({ text: 'a', request: { ...request, start } })).toBe(true);
    }
    for (const start of [
      1.5,
      Number.NaN,
      Number.POSITIVE_INFINITY,
      2 ** 53,
      '1',
      null,
      undefined,
    ]) {
      expect(isInput({ text: 'a', request: { ...request, start } })).toBe(false);
    }
  });
});

describe('worker.ts', () => {
  it('answers an operation, and refuses input of the wrong shape', async () => {
    const input: Input = { text: 'ab', request: { operation: 'case', style: 'upper' } };
    const replies = await talkToWorker(
      () => import('../../src/tools/textops/worker.ts'),
      [
        { type: 'run', id: 1, input },
        { type: 'run', id: 2, input: { text: 'ab', request: { operation: 'case', style: 'x' } } },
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
      output: { result: { ok: true, text: 'AB' } },
    });
    expect(answer(2)).toEqual({
      type: 'error',
      id: 2,
      message: 'the worker received input it cannot work with',
    });
  });
});
