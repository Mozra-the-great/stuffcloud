import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { Desk } from '../src/account/desk/desk.svelte.ts';
import type { ListResult, Stop } from '../src/account/desk/lists.ts';
import { i18n } from '../src/i18n/index.ts';

// What an admin page with a list does with an answer (#39); the pages are in admin-access.test.ts.

type Answer = ListResult<string>;

const LOST: Answer = { kind: 'unreachable' };
const read = (...items: string[]): Answer => ({ kind: 'read', items });

interface Made {
  readonly desk: Desk<string>;
  readonly reads: ReturnType<typeof vi.fn<() => Promise<Answer>>>;
  readonly left: string[];
  readonly heading: HTMLElement;
}

function make(...answers: Answer[]): Made {
  const reads = vi.fn<() => Promise<Answer>>(() => Promise.resolve(answers.shift() ?? LOST));
  const left: string[] = [];
  const desk = new Desk<string>(reads, () => ({
    onsignedout: () => void left.push('signed-out'),
    onforbidden: () => void left.push('forbidden'),
  }));
  const heading = document.createElement('h2');
  heading.tabIndex = -1;
  document.body.append(heading);
  desk.heading = heading;
  return { desk, reads, left, heading };
}

beforeEach(() => {
  i18n.setLocale('en');
});

afterEach(() => {
  document.body.replaceChildren();
});

describe('the list', () => {
  it('is neither there nor missing before the first answer', () => {
    const { desk } = make();
    expect([desk.items, desk.silent, desk.working]).toEqual([undefined, false, false]);
  });

  it('takes the focus to the heading only when it goes away', async () => {
    const { desk, heading } = make(LOST, read('a'), LOST);
    expect(await desk.load()).toBe(false);
    expect(desk.silent).toBe(true);
    expect(document.activeElement).toBe(document.body);
    expect(await desk.load()).toBe(true);
    expect([desk.items, desk.silent]).toEqual([['a'], false]);
    expect(await desk.load()).toBe(false);
    expect(desk.items).toBeUndefined();
    expect(document.activeElement).toBe(heading);
  });

  it('does not show the one of before while it is read again', async () => {
    const { desk, reads, heading } = make(read('a'));
    await desk.load();
    let send: (answer: Answer) => void = () => undefined;
    reads.mockReturnValueOnce(
      new Promise<Answer>((resolve) => {
        send = resolve;
      }),
    );
    const renewed = desk.renew();
    expect(desk.items).toBeUndefined();
    await vi.waitFor(() => {
      expect(reads).toHaveBeenCalledTimes(2);
    });
    expect(document.activeElement).toBe(heading);
    // The heading of the list takes the place of what was focused meanwhile.
    heading.remove();
    const next = document.createElement('h2');
    next.tabIndex = -1;
    document.body.append(next);
    desk.heading = next;
    send(read('b'));
    await renewed;
    expect(desk.items).toEqual(['b']);
    expect(document.activeElement).toBe(next);
  });

  it('leaves the focus where the visitor has taken it meanwhile', async () => {
    const { desk, reads } = make(read('a'));
    await desk.load();
    const elsewhere = document.createElement('button');
    document.body.append(elsewhere);
    reads.mockImplementationOnce(() => {
      elsewhere.focus();
      return Promise.resolve(read('b'));
    });
    await desk.renew();
    expect(document.activeElement).toBe(elsewhere);
  });

  it('is renewed on a page that has no heading any more', async () => {
    const { desk } = make(read('a'));
    desk.heading = undefined;
    await expect(desk.renew()).resolves.toBeUndefined();
    expect(desk.items).toEqual(['a']);
  });

  it('changes nothing on a page that is left', async () => {
    const { desk, left } = make({ kind: 'signed-out' }, read('a'));
    desk.close();
    expect(await desk.load()).toBe(false);
    expect(await desk.load()).toBe(false);
    expect([desk.items, desk.silent, desk.notice, left]).toEqual([undefined, false, undefined, []]);
  });
});

describe('a write that did not work', () => {
  const REFUSED = 'The server refused the request. Reload the page and try again.';

  const CASES: readonly (readonly [Stop, string | RegExp, readonly string[], number])[] = [
    [{ kind: 'changed' }, /changed in the meantime/, [], 1],
    [{ kind: 'gone' }, /not there any more/, [], 1],
    [{ kind: 'conflict' }, REFUSED, [], 0],
    [{ kind: 'limit' }, REFUSED, [], 0],
    [{ kind: 'step-up-needed' }, REFUSED, [], 0],
    [{ kind: 'content-blocked' }, REFUSED, [], 0],
    [{ kind: 'fields', fields: new Map() }, REFUSED, [], 0],
    [{ kind: 'refused' }, REFUSED, [], 0],
    [{ kind: 'unreachable' }, /./, [], 0],
    [{ kind: 'signed-out' }, '', ['signed-out'], 0],
    [{ kind: 'forbidden' }, '', ['forbidden'], 0],
  ];

  it.each(CASES)('%j is said, or ends the page', async (stop, text, exits, count) => {
    const { desk, reads, left } = make(read('a'));
    await desk.stop(stop, {});
    expect(desk.notice?.() ?? '').toMatch(text);
    expect(left).toEqual(exits);
    expect(reads).toHaveBeenCalledTimes(count);
  });

  it('is compared with the list before when the answer was lost', async () => {
    const { desk } = make(read('a'), read('a', 'b'), LOST);
    const lost = vi.fn(() => (): string => 'compared');
    await desk.load();
    await desk.stop({ kind: 'unreachable' }, {}, lost);
    expect(lost).toHaveBeenCalledExactlyOnceWith(['a'], ['a', 'b']);
    expect(desk.notice?.()).toBe('compared');
    await desk.stop({ kind: 'unreachable' }, {}, lost);
    expect(lost).toHaveBeenCalledTimes(1);
    expect(desk.notice?.()).toMatch(/not certain that it was done/);
  });

  it('is compared with nothing when no list was there before', async () => {
    const { desk } = make(read('a'));
    const lost = vi.fn(() => (): string => 'compared');
    await desk.stop({ kind: 'unreachable' }, {}, lost);
    expect(lost).toHaveBeenCalledExactlyOnceWith([], ['a']);
  });

  it('is not said on a page that is left', async () => {
    const { desk } = make(read('a'));
    desk.close();
    await desk.stop({ kind: 'unreachable' }, {}, () => (): string => 'compared');
    expect(desk.notice).toBeUndefined();
  });
});

describe('without a heading', () => {
  // The pages do not wait for these promises: an error in one would fail no test there, so it is awaited here.
  it('leaves the focus where it is when the list goes away', async () => {
    const { desk } = make(read('a'), LOST);
    desk.heading = undefined;
    expect(await desk.load()).toBe(true);
    await expect(desk.load()).resolves.toBe(false);
    await expect(desk.arrive()).resolves.toBeUndefined();
    expect(document.activeElement).toBe(document.body);
  });

  it('ends the work without an error', async () => {
    const { desk } = make();
    desk.heading = undefined;
    await expect(desk.run(() => Promise.resolve())).resolves.toBeUndefined();
    expect(desk.working).toBe(false);
    expect(document.activeElement).toBe(document.body);
  });
});

describe('one thing at a time', () => {
  it('does not start a second one', async () => {
    const { desk } = make();
    const second = vi.fn(() => Promise.resolve());
    let end = (): void => undefined;
    const first = desk.run(
      () =>
        new Promise<void>((resolve) => {
          end = resolve;
        }),
    );
    expect(desk.working).toBe(true);
    await desk.run(second);
    expect(second).not.toHaveBeenCalled();
    end();
    await first;
    expect(desk.working).toBe(false);
    await desk.run(second);
    expect(second).toHaveBeenCalledTimes(1);
  });

  it('leaves the focus where the work has put it, and never lets it get lost', async () => {
    const { desk, heading } = make();
    const field = document.createElement('input');
    document.body.append(field);
    await desk.run(() => {
      field.focus();
      return Promise.resolve();
    });
    expect(document.activeElement).toBe(field);
    await desk.run(() => {
      field.remove();
      return Promise.resolve();
    });
    expect(document.activeElement).toBe(heading);
  });
});
