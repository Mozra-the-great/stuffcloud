import { afterEach, describe, expect, it, vi } from 'vitest';
import { COARSE_POINTER, watchCoarsePointer } from '../../src/tools/image-edit/pointer.ts';

afterEach(() => {
  vi.unstubAllGlobals();
});

/** A media query list the test can change by hand. */
function fakeQuery(matches: boolean): {
  readonly list: {
    matches: boolean;
    addEventListener: ReturnType<typeof vi.fn>;
    removeEventListener: ReturnType<typeof vi.fn>;
  };
  readonly change: (next: boolean) => void;
} {
  const listeners: (() => void)[] = [];
  const list = {
    matches,
    addEventListener: vi.fn((_type: string, listener: () => void) => {
      listeners.push(listener);
    }),
    removeEventListener: vi.fn((_type: string, listener: () => void) => {
      listeners.splice(listeners.indexOf(listener), 1);
    }),
  };
  return {
    list,
    change: (next) => {
      list.matches = next;
      for (const listener of [...listeners]) {
        listener();
      }
    },
  };
}

describe('watchCoarsePointer', () => {
  it('asks the browser whether the main pointer is a finger and says so at once', () => {
    const asked: string[] = [];
    const query = fakeQuery(true);
    vi.stubGlobal('matchMedia', (text: string) => {
      asked.push(text);
      return query.list;
    });
    const seen: boolean[] = [];
    watchCoarsePointer((coarse) => seen.push(coarse));
    expect(asked).toEqual(['(pointer: coarse)']);
    expect(COARSE_POINTER).toBe('(pointer: coarse)');
    expect(seen).toEqual([true]);
    expect(query.list.addEventListener).toHaveBeenCalledWith('change', expect.any(Function));
  });

  it('says no for a mouse', () => {
    vi.stubGlobal('matchMedia', () => fakeQuery(false).list);
    const seen: boolean[] = [];
    watchCoarsePointer((coarse) => seen.push(coarse));
    expect(seen).toEqual([false]);
  });

  it('follows the device while it is watched, and stops when told to', () => {
    const query = fakeQuery(false);
    vi.stubGlobal('matchMedia', () => query.list);
    const seen: boolean[] = [];
    const stop = watchCoarsePointer((coarse) => seen.push(coarse));
    query.change(true);
    query.change(false);
    expect(seen).toEqual([false, true, false]);
    stop();
    expect(query.list.removeEventListener).toHaveBeenCalledTimes(1);
    expect(query.list.removeEventListener.mock.calls[0]?.[0]).toBe('change');
    query.change(true);
    expect(seen).toEqual([false, true, false]);
  });

  it('says no where the browser cannot tell, and has nothing to stop', () => {
    vi.stubGlobal('matchMedia', undefined);
    const seen: boolean[] = [];
    const stop = watchCoarsePointer((coarse) => seen.push(coarse));
    expect(seen).toEqual([false]);
    expect(stop()).toBeUndefined();
  });
});
