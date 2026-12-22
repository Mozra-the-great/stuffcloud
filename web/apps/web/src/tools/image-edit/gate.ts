import { MAX_PIXELS } from '../../images/limits.ts';

/**
 * The pixels of the pictures that are worked on at once, whatever the number of workers: as many as the largest
 * picture the tool takes. Two small pictures go through side by side, two of 50 MP one after the other.
 * Measured in `docs/PERFORMANCE.md` ("Memory of two large edits").
 */
export const PIXELS_AT_ONCE = MAX_PIXELS;

export interface Gate {
  /** Calls `work` as soon as `weight` fits next to what runs, in the order of the calls, and gives its result. */
  readonly run: <T>(weight: number, work: () => Promise<T>) => Promise<T>;
}

/**
 * Lets work through while the weights of what runs add up to at most `capacity`; something heavier runs alone.
 * It needs no cancelling of its own: an aborted or terminated pool rejects what runs, which lets the
 * next one through, and the pool rejects that at once as well.
 */
export function createGate(capacity: number): Gate {
  const waiting: { readonly weight: number; readonly start: () => void }[] = [];
  let load = 0;

  function next(): void {
    const first = waiting[0];
    if (first === undefined || (load > 0 && load + first.weight > capacity)) {
      return;
    }
    waiting.shift();
    load += first.weight;
    first.start();
    next();
  }

  return {
    run: async (weight, work) => {
      await new Promise<void>((start) => {
        waiting.push({ weight, start });
        next();
      });
      try {
        return await work();
      } finally {
        load -= weight;
        next();
      }
    },
  };
}
