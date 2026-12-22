import { afterEach, describe, expect, it, vi } from 'vitest';
import {
  frameTakesPointer,
  hovers,
  TOUCH_SCREEN,
  watchTouchScreen,
} from '../../src/tools/image-edit/pointer.ts';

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

describe('watchTouchScreen', () => {
  it('asks the browser whether the device can be touched at all and says so at once', () => {
    const asked: string[] = [];
    const query = fakeQuery(true);
    vi.stubGlobal('matchMedia', (text: string) => {
      asked.push(text);
      return query.list;
    });
    const seen: boolean[] = [];
    watchTouchScreen((touch) => seen.push(touch));
    expect(asked).toEqual(['(any-pointer: coarse)']);
    expect(TOUCH_SCREEN).toBe('(any-pointer: coarse)');
    expect(seen).toEqual([true]);
    expect(query.list.addEventListener).toHaveBeenCalledWith('change', expect.any(Function));
  });

  it('says no for a device without a touch screen', () => {
    vi.stubGlobal('matchMedia', () => fakeQuery(false).list);
    const seen: boolean[] = [];
    watchTouchScreen((touch) => seen.push(touch));
    expect(seen).toEqual([false]);
  });

  it('follows the device while it is watched, and stops when told to', () => {
    const query = fakeQuery(false);
    vi.stubGlobal('matchMedia', () => query.list);
    const seen: boolean[] = [];
    const stop = watchTouchScreen((touch) => seen.push(touch));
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
    const stop = watchTouchScreen((touch) => seen.push(touch));
    expect(seen).toEqual([false]);
    expect(stop).not.toThrow();
  });
});

describe('frameTakesPointer', () => {
  it.each([
    // Without a touch screen there is no swipe to lose.
    { touchScreen: false, hovering: false, byTouch: false, takes: true },
    { touchScreen: false, hovering: true, byTouch: true, takes: true },
    // With one the frame lies still, until a mouse or a pen is over it or the visitor asked for it.
    { touchScreen: true, hovering: false, byTouch: false, takes: false },
    { touchScreen: true, hovering: true, byTouch: false, takes: true },
    { touchScreen: true, hovering: false, byTouch: true, takes: true },
  ])(
    'touch screen $touchScreen, hovering $hovering, by touch $byTouch: $takes',
    ({ takes, ...state }) => {
      expect(frameTakesPointer(state)).toBe(takes);
    },
  );
});

describe('hovers', () => {
  it('is true for a mouse and a pen, false for a finger', () => {
    expect(hovers({ pointerType: 'mouse' })).toBe(true);
    expect(hovers({ pointerType: 'pen' })).toBe(true);
    expect(hovers({ pointerType: 'touch' })).toBe(false);
  });
});
