import { beforeEach, describe, expect, it, vi } from 'vitest';
import type * as DiffModule from 'diff';

// The alignment gives up when the time budget is used up. Real texts that take that long make a
// slow and unreliable test, so the library is wrapped (issue #162, StrykerJS): a switch makes one of
// its functions answer `undefined` as it does on a timeout, and every call is recorded with the
// options it got.
/** The `timeout` of the options a function of the library got. */
function timeoutOf(options: unknown): unknown {
  return (options as { timeout?: unknown } | undefined)?.timeout;
}

const control = vi.hoisted(() => ({
  expire: new Set<string>(),
  calls: [] as { name: string; timeout: unknown }[],
  arrays: undefined as undefined | { added?: boolean; removed?: boolean; count: number }[],
}));

vi.mock('diff', async (importOriginal) => {
  const actual: typeof DiffModule = await importOriginal();
  return {
    ...actual,
    diffWords: (...args: Parameters<typeof actual.diffWords>) => {
      control.calls.push({ name: 'diffWords', timeout: timeoutOf(args[2]) });
      return control.expire.has('diffWords') ? undefined : actual.diffWords(...args);
    },
    diffWordsWithSpace: (...args: Parameters<typeof actual.diffWordsWithSpace>) => {
      control.calls.push({ name: 'diffWordsWithSpace', timeout: timeoutOf(args[2]) });
      return control.expire.has('diffWordsWithSpace')
        ? undefined
        : actual.diffWordsWithSpace(...args);
    },
    diffArrays: (...args: Parameters<typeof actual.diffArrays>) => {
      control.calls.push({ name: 'diffArrays', timeout: timeoutOf(args[2]) });
      if (control.expire.has('diffArrays')) {
        return undefined;
      }
      return control.arrays ?? actual.diffArrays(...args);
    },
  };
});

const { runTask, TIME_BUDGET_MS } = await import('../../src/tools/diff/task.ts');
type Input = Parameters<typeof runTask>[0];
type Output = ReturnType<typeof runTask>;

const progress = (): void => undefined;

function run(input: Partial<Input> & Pick<Input, 'before' | 'after' | 'unit'>): Output {
  return runTask({ ignoreWhitespace: false, context: -1, ...input }, { progress });
}

function lines(
  before: string,
  after: string,
  extra: Partial<Input> = {},
): Extract<Output, { unit: 'lines' }> {
  const output = run({ before, after, unit: 'lines', ...extra });
  if (output.unit !== 'lines') {
    throw new Error('expected the line view');
  }
  return output;
}

function words(
  before: string,
  after: string,
  extra: Partial<Input> = {},
): Extract<Output, { unit: 'words' }> {
  const output = run({ before, after, unit: 'words', ...extra });
  if (output.unit !== 'words') {
    throw new Error('expected the word view');
  }
  return output;
}

beforeEach(() => {
  control.expire.clear();
  control.calls.length = 0;
  control.arrays = undefined;
});

describe('the budget of the whole comparison', () => {
  it('is handed to the word diff, 4 seconds unless the input says otherwise', () => {
    words('a b', 'a c');
    words('a b', 'a c', { budgetMs: 50 });
    words('a b', 'a c', { ignoreWhitespace: true });
    words('a b', 'a c', { ignoreWhitespace: true, budgetMs: 70 });
    expect(TIME_BUDGET_MS).toBe(4000);
    expect(control.calls).toEqual([
      { name: 'diffWordsWithSpace', timeout: 4000 },
      { name: 'diffWordsWithSpace', timeout: 50 },
      { name: 'diffWords', timeout: 4000 },
      { name: 'diffWords', timeout: 70 },
    ]);
  });

  it('is handed to the line diff', () => {
    lines('a\nb', 'a\nc');
    lines('a\nb', 'a\nc', { budgetMs: 60 });
    expect(control.calls.filter((call) => call.name === 'diffArrays')).toEqual([
      { name: 'diffArrays', timeout: 4000 },
      { name: 'diffArrays', timeout: 60 },
    ]);
  });

  it('shows two texts that ran out of time as removed and added, in the word view', () => {
    control.expire.add('diffWordsWithSpace');
    expect(words('one two', 'one three')).toEqual({
      unit: 'words',
      segments: [
        { text: 'one two', kind: 'removed' },
        { text: 'one three', kind: 'added' },
      ],
      stats: { added: 2, removed: 2, unchanged: 0 },
      degraded: true,
    });
  });

  it('shows two texts that ran out of time as removed and added, in the line view', () => {
    control.expire.add('diffArrays');
    const output = lines('a\nb', 'c\nd\ne');
    expect(output.degraded).toBe(true);
    expect(output.stats).toEqual({ added: 3, removed: 2, unchanged: 0 });
  });
});

describe('a side without text needs no search, so it never runs out of time', () => {
  it('in the word view', () => {
    control.expire.add('diffWords');
    control.expire.add('diffWordsWithSpace');
    for (const ignoreWhitespace of [false, true]) {
      expect(words('', 'a b', { ignoreWhitespace })).toEqual({
        unit: 'words',
        segments: [{ text: 'a b', kind: 'added' }],
        stats: { added: 2, removed: 0, unchanged: 0 },
        degraded: false,
      });
      expect(words('a b', '', { ignoreWhitespace })).toEqual({
        unit: 'words',
        segments: [{ text: 'a b', kind: 'removed' }],
        stats: { added: 0, removed: 2, unchanged: 0 },
        degraded: false,
      });
      expect(words('', '', { ignoreWhitespace })).toEqual({
        unit: 'words',
        segments: [],
        stats: { added: 0, removed: 0, unchanged: 0 },
        degraded: false,
      });
    }
    expect(control.calls).toEqual([]);
  });

  it('in the line view', () => {
    control.expire.add('diffArrays');
    expect(lines('', 'a\nb').degraded).toBe(false);
    expect(lines('a\nb', '').degraded).toBe(false);
    expect(lines('', '').degraded).toBe(false);
    expect(lines('', 'a\nb').stats).toEqual({ added: 2, removed: 0, unchanged: 0 });
    expect(lines('a\nb', '').stats).toEqual({ added: 0, removed: 2, unchanged: 0 });
    expect(control.calls).toEqual([]);
  });
});

describe('the budget of one changed line pair', () => {
  it('is 100 milliseconds, with or without white space that counts', () => {
    lines('x y\nsame', 'x z\nsame');
    lines('x y\nsame', 'x z\nsame', { ignoreWhitespace: true });
    expect(control.calls.filter((call) => call.name !== 'diffArrays')).toEqual([
      { name: 'diffWordsWithSpace', timeout: 100 },
      { name: 'diffWords', timeout: 100 },
    ]);
  });

  it('shows a pair that ran out of time as one removed and one added piece', () => {
    control.expire.add('diffWordsWithSpace');
    const output = lines('x y\nsame', 'x z\nsame');
    expect(output.degraded).toBe(false);
    expect(output.rows[0]).toEqual({
      kind: 'changed',
      before: 1,
      after: 1,
      left: [{ text: 'x y', kind: 'removed' }],
      right: [{ text: 'x z', kind: 'added' }],
    });
  });

  it('keeps the words of a pair that finished', () => {
    const output = lines('x y\nsame', 'x z\nsame');
    expect(output.rows[0]).toMatchObject({
      left: [
        { text: 'x ', kind: 'same' },
        { text: 'y', kind: 'removed' },
      ],
    });
  });
});

describe('what the line comparison may return', () => {
  it('never pairs an added run with the run after it', () => {
    control.arrays = [
      { added: true, count: 1 },
      { added: true, count: 1 },
    ];
    const output = lines('x', 'a\nb');
    expect(output.rows).toEqual([
      { kind: 'added', after: 1, right: [{ text: 'a', kind: 'added' }] },
      { kind: 'added', after: 2, right: [{ text: 'b', kind: 'added' }] },
    ]);
  });
});
