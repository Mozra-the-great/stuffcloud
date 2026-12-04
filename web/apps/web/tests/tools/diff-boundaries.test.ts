import { describe, expect, it } from 'vitest';
import {
  MAX_INTRA_LINE,
  fold,
  isInput,
  runTask,
  type Input,
  type Output,
  type Row,
} from '../../src/tools/diff/task.ts';
import { talkToWorkerDetailed } from '../worker-entry.ts';

// What the other diff tests leave open (issue #162, StrykerJS survivors): the guard on what is no
// object, line ends of lines longer than one character, the exact length at which a line pair is no
// longer compared word by word, white space that counts and white space that does not, the words
// of a segment that is only white space, and `worker.ts` run as a worker.

const progress = (): void => undefined;

function lines(
  before: string,
  after: string,
  options: Partial<Input> = {},
): Extract<Output, { unit: 'lines' }> {
  const output = runTask(
    { before, after, unit: 'lines', ignoreWhitespace: false, context: -1, ...options },
    { progress },
  );
  if (output.unit !== 'lines') {
    throw new Error('expected the line view');
  }
  return output;
}

function words(
  before: string,
  after: string,
  options: Partial<Input> = {},
): Extract<Output, { unit: 'words' }> {
  const output = runTask(
    { before, after, unit: 'words', ignoreWhitespace: false, context: -1, ...options },
    { progress },
  );
  if (output.unit !== 'words') {
    throw new Error('expected the word view');
  }
  return output;
}

describe('the input guard', () => {
  const input: Input = {
    before: 'a',
    after: 'b',
    unit: 'lines',
    ignoreWhitespace: false,
    context: 3,
  };

  it('answers false, and does not throw, for what is not an object', () => {
    for (const value of [undefined, null, 0, 5, true, 'text', Symbol('s')]) {
      expect(isInput(value)).toBe(false);
    }
    expect(isInput(input)).toBe(true);
  });

  it('wants a context that is a number, a whole one, and at least -1', () => {
    expect(isInput({ ...input, context: -1 })).toBe(true);
    expect(isInput({ ...input, context: -2 })).toBe(false);
    expect(isInput({ ...input, context: 1.5 })).toBe(false);
    expect(isInput({ ...input, context: '3' })).toBe(false);
    expect(isInput({ ...input, context: Number.NaN })).toBe(false);
  });
});

describe('line ends', () => {
  it('drops the carriage return of a line, and only that', () => {
    const output = lines('abc\r\ndef\r\n', 'abc\ndef\n');
    expect(output.rows).toEqual([
      { kind: 'same', before: 1, after: 1, text: 'abc' },
      { kind: 'same', before: 2, after: 2, text: 'def' },
    ]);
    expect(lines('abc\r\r\ndef', 'x').rows[0]).toMatchObject({ left: [{ text: 'abc\r' }] });
  });
});

describe('the length at which a changed line pair is compared word by word', () => {
  const pad = (length: number, last: string): string =>
    `${'w'.repeat(length - last.length - 1)} ${last}`;
  const first = (output: Extract<Output, { unit: 'lines' }>): Row | undefined => output.rows[0];

  it('compares words up to exactly the limit, on both sides', () => {
    const before = pad(MAX_INTRA_LINE, 'one');
    const after = pad(MAX_INTRA_LINE, 'two');
    expect(before).toHaveLength(MAX_INTRA_LINE);
    expect(first(lines(before, after))).toMatchObject({
      kind: 'changed',
      left: [
        { text: `${'w'.repeat(MAX_INTRA_LINE - 4)} `, kind: 'same' },
        { text: 'one', kind: 'removed' },
      ],
      right: [
        { text: `${'w'.repeat(MAX_INTRA_LINE - 4)} `, kind: 'same' },
        { text: 'two', kind: 'added' },
      ],
    });
  });

  it('shows a pair as replaced as soon as either side is one character longer', () => {
    const exact = pad(MAX_INTRA_LINE, 'one');
    const longer = pad(MAX_INTRA_LINE + 1, 'two');
    expect(first(lines(exact, longer))).toMatchObject({
      kind: 'changed',
      left: [{ text: exact, kind: 'removed' }],
      right: [{ text: longer, kind: 'added' }],
    });
    expect(first(lines(longer, exact))).toMatchObject({
      kind: 'changed',
      left: [{ text: longer, kind: 'removed' }],
      right: [{ text: exact, kind: 'added' }],
    });
    expect(first(lines(longer, 'short'))).toMatchObject({
      left: [{ text: longer, kind: 'removed' }],
      right: [{ text: 'short', kind: 'added' }],
    });
    expect(first(lines('short', longer))).toMatchObject({
      left: [{ text: 'short', kind: 'removed' }],
      right: [{ text: longer, kind: 'added' }],
    });
  });
});

describe('white space that does not count', () => {
  const unchanged = (before: string, after: string): boolean =>
    lines(before, after, { ignoreWhitespace: true }).stats.unchanged === 1;

  it('folds every run of white space into one space and trims the ends', () => {
    expect(unchanged('a  b', 'a b')).toBe(true);
    expect(unchanged('a\t \tb', 'a b')).toBe(true);
    expect(unchanged('  a b  ', 'a b')).toBe(true);
    expect(unchanged('\ta   b\t', ' a b ')).toBe(true);
  });

  it('still tells a space from none, and one word from two', () => {
    expect(unchanged('a b', 'ab')).toBe(false);
    expect(unchanged('a b c', 'a bc')).toBe(false);
    expect(unchanged('ab', 'a  b')).toBe(false);
  });
});

describe('counting words', () => {
  it('counts a word as one however long it is, and a segment of only white space as none', () => {
    const output = words('one  two', 'one two three', { ignoreWhitespace: false });
    expect(output.stats).toEqual({ added: 1, removed: 0, unchanged: 2 });
    const spaced = words('a bb', 'a  bb');
    expect(spaced.stats.added).toBe(0);
    expect(spaced.stats.removed).toBe(0);
    expect(spaced.stats.unchanged).toBe(2);
    expect(spaced.segments.some((segment) => segment.text.trim() === '')).toBe(true);
  });

  it('counts every word of a long run of white space between texts', () => {
    expect(words('aaa  bbb  ccc', 'aaa').stats).toEqual({ added: 0, removed: 2, unchanged: 1 });
  });
});

describe('folding at the ends', () => {
  const same = (n: number): Row => ({ kind: 'same', before: n, after: n, text: String(n) });
  const changed: Row = { kind: 'removed', before: 9, left: [{ text: 'x', kind: 'removed' }] };

  it('keeps the context after the last change and does not run past the end', () => {
    const rows = [same(1), same(2), same(3), same(4), same(5), changed];
    expect(fold(rows, 2)).toEqual([{ kind: 'skipped', count: 3 }, same(4), same(5), changed]);
    expect(fold(rows, Number.MAX_SAFE_INTEGER)).toEqual(rows);
    expect(fold([changed, same(1), same(2), same(3), same(4)], 1)).toEqual([
      changed,
      same(1),
      { kind: 'skipped', count: 3 },
    ]);
  });
});

describe('the worker file', () => {
  it('answers from worker.ts: a comparison, and a refusal of what is no input', async () => {
    const input: Input = {
      before: 'a\nb',
      after: 'a\nc',
      unit: 'lines',
      ignoreWhitespace: false,
      context: 3,
    };
    const replies = await talkToWorkerDetailed(
      () => import('../../src/tools/diff/worker.ts'),
      [
        { type: 'run', id: 1, input },
        { type: 'run', id: 2, input: { ...input, unit: 'chars' } },
      ],
    );
    const answer = (id: number): unknown =>
      replies
        .map((reply) => reply.message as { id: number; type: string })
        .find((message) => message.id === id && message.type !== 'progress');
    expect(answer(1)).toMatchObject({ type: 'result', id: 1, output: { unit: 'lines' } });
    expect(answer(2)).toEqual({
      type: 'error',
      id: 2,
      message: 'the worker received input it cannot work with',
    });
  });
});
