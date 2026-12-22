import { createWorkerPool, PoolTerminatedError } from '@stuffcloud/tools';
import { describe, expect, it } from 'vitest';
import { MAX_PIXELS } from '../../src/images/limits.ts';
import { createGate, PIXELS_AT_ONCE, type Gate } from '../../src/tools/image-edit/gate.ts';

/** Lets every promise that can go on do so. */
const settle = (): Promise<void> => new Promise((done) => setTimeout(done, 0));

/** Work that says when it started and ends when the test says so. */
function jobs(gate: Gate): {
  readonly started: string[];
  readonly add: (name: string, weight: number) => Promise<string>;
  readonly finish: (name: string) => Promise<void>;
  readonly fail: (name: string) => Promise<void>;
} {
  const started: string[] = [];
  const ends = new Map<string, { resolve: () => void; reject: (error: Error) => void }>();
  return {
    started,
    add: (name, weight) =>
      gate.run(weight, () => {
        started.push(name);
        return new Promise<string>((resolve, reject) => {
          ends.set(name, {
            resolve: () => {
              resolve(name);
            },
            reject,
          });
        });
      }),
    finish: async (name) => {
      ends.get(name)?.resolve();
      await settle();
    },
    fail: async (name) => {
      ends.get(name)?.reject(new Error(name));
      await settle();
    },
  };
}

describe('createGate', () => {
  it('lets the editor work on as many pixels as its largest picture has', () => {
    expect(PIXELS_AT_ONCE).toBe(MAX_PIXELS);
    expect(PIXELS_AT_ONCE).toBe(50_000_000);
  });

  it('lets work through side by side up to exactly the capacity', async () => {
    const work = jobs(createGate(10));
    const all = [work.add('a', 4), work.add('b', 6), work.add('c', 1)];
    await settle();
    expect(work.started).toEqual(['a', 'b']);
    await work.finish('a');
    expect(work.started).toEqual(['a', 'b', 'c']);
    await work.finish('b');
    await work.finish('c');
    expect(await Promise.all(all)).toEqual(['a', 'b', 'c']);
  });

  it('runs two pictures that are one pixel too many one after the other', async () => {
    const work = jobs(createGate(10));
    void work.add('a', 5);
    void work.add('b', 6);
    await settle();
    expect(work.started).toEqual(['a']);
    await work.finish('a');
    expect(work.started).toEqual(['a', 'b']);
  });

  it('runs something heavier than the capacity alone', async () => {
    const work = jobs(createGate(10));
    void work.add('small', 1);
    void work.add('huge', 11);
    void work.add('last', 1);
    await settle();
    expect(work.started).toEqual(['small']);
    await work.finish('small');
    expect(work.started).toEqual(['small', 'huge']);
    await work.finish('huge');
    expect(work.started).toEqual(['small', 'huge', 'last']);
  });

  it('keeps the order: a small one does not overtake a large one that waits', async () => {
    const work = jobs(createGate(10));
    void work.add('a', 8);
    void work.add('b', 8);
    void work.add('c', 1);
    await settle();
    expect(work.started).toEqual(['a']);
    await work.finish('a');
    expect(work.started).toEqual(['a', 'b', 'c']);
  });

  it('gives the room back when work fails, and passes the error on', async () => {
    const work = jobs(createGate(10));
    const failed = expect(work.add('a', 10)).rejects.toThrow('a');
    void work.add('b', 10);
    await settle();
    await work.fail('a');
    await failed;
    expect(work.started).toEqual(['a', 'b']);
    await work.finish('b');
    void work.add('c', 10);
    await settle();
    expect(work.started).toEqual(['a', 'b', 'c']);
  });

  it('empties when the pool behind it is cancelled or terminated: no work is left waiting', async () => {
    const pool = createWorkerPool<string, string>({
      create: () => ({
        postMessage: () => undefined,
        terminate: () => undefined,
        addEventListener: () => undefined,
      }),
      size: 2,
    });
    const gate = createGate(10);
    const stop = new AbortController();
    const cancelled = Promise.allSettled(
      ['a', 'b', 'c'].map((name) => gate.run(10, () => pool.run(name, { signal: stop.signal }))),
    );
    await settle();
    expect(pool.running).toBe(1);
    stop.abort();
    expect((await cancelled).map((result) => result.status)).toEqual([
      'rejected',
      'rejected',
      'rejected',
    ]);
    const ended = Promise.allSettled(['d', 'e'].map((name) => gate.run(10, () => pool.run(name))));
    await settle();
    expect(pool.running).toBe(1);
    pool.terminate();
    for (const result of await ended) {
      expect(result.status === 'rejected' && result.reason).toBeInstanceOf(PoolTerminatedError);
    }
  });
});
