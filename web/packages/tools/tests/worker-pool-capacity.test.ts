import { describe, expect, it } from 'vitest';
import { createWorkerPool, WorkerCrashError, type WorkerPool } from '../src/index.ts';
import { Factory, flush, type FakeWorker } from './fake-worker.ts';

function pool(
  size: number,
  capacity: number | undefined,
  factory: Factory,
): WorkerPool<string, string> {
  return createWorkerPool<string, string>({
    create: factory.create,
    size,
    ...(capacity === undefined ? {} : { capacity }),
  });
}

function worker(factory: Factory, index: number): FakeWorker {
  const found = factory.workers[index];
  if (found === undefined) {
    throw new Error(`worker ${String(index)} was not started`);
  }
  return found;
}

function result(target: FakeWorker, output: unknown): void {
  target.reply({ type: 'result', id: target.lastId(), output });
}

/** The inputs a worker was given, in order. */
function inputs(target: FakeWorker): string[] {
  return target.sent.map((sent) => (sent.message as { input: string }).input);
}

/** Settles into a value the test can inspect, so a rejection is never unhandled. */
function track<T>(promise: Promise<T>): {
  readonly state: () => 'pending' | 'resolved' | 'rejected';
  readonly value: () => unknown;
} {
  let state: 'pending' | 'resolved' | 'rejected' = 'pending';
  let value: unknown;
  promise.then(
    (output) => {
      state = 'resolved';
      value = output;
    },
    (error: unknown) => {
      state = 'rejected';
      value = error;
    },
  );
  return { state: (): typeof state => state, value: (): unknown => value };
}

describe('the capacity of a pool', () => {
  it('has none unless asked for: only the size limits the jobs', () => {
    const factory = new Factory();
    const instance = pool(2, undefined, factory);
    expect(instance.capacity).toBe(Number.POSITIVE_INFINITY);
    void instance.run('a', { weight: 1e12 });
    void instance.run('b', { weight: 1e12 });
    expect(instance.running).toBe(2);
    expect(instance.load).toBe(2e12);
  });

  it('is reported', () => {
    expect(pool(1, 50, new Factory()).capacity).toBe(50);
  });

  it.each([0, -1, Number.NaN, Number.NEGATIVE_INFINITY])('refuses the capacity %j', (capacity) => {
    expect(() => pool(1, capacity, new Factory())).toThrow(
      new RangeError(`the pool capacity must be more than 0, got ${String(capacity)}`),
    );
  });

  it('takes a capacity of infinity as no limit, and a small positive one', () => {
    expect(pool(1, Number.POSITIVE_INFINITY, new Factory()).capacity).toBe(
      Number.POSITIVE_INFINITY,
    );
    expect(pool(1, 0.5, new Factory()).capacity).toBe(0.5);
  });
});

describe('the weight of a job', () => {
  it.each([-1, Number.NaN, Number.POSITIVE_INFINITY, Number.NEGATIVE_INFINITY])(
    'refuses the weight %j without starting a worker',
    async (weight) => {
      const factory = new Factory();
      const instance = pool(1, 10, factory);
      await expect(instance.run('a', { weight })).rejects.toThrow(
        new RangeError(`the job weight must be a number of at least 0, got ${String(weight)}`),
      );
      expect(factory.workers).toHaveLength(0);
      expect(instance.queued).toBe(0);
    },
  );

  it('is 1 when it is not given, so a count of jobs is a capacity too', async () => {
    const factory = new Factory();
    const instance = pool(3, 2, factory);
    const jobs = ['a', 'b', 'c'].map((input) => instance.run(input));
    expect(instance.running).toBe(2);
    expect(instance.queued).toBe(1);
    expect(instance.load).toBe(2);
    result(worker(factory, 0), 'A');
    await jobs[0];
    expect(instance.running).toBe(2);
    expect(instance.queued).toBe(0);
    result(worker(factory, 1), 'B');
    result(worker(factory, 0), 'C');
    await Promise.all(jobs);
    expect(instance.load).toBe(0);
  });

  it('may be 0', async () => {
    const factory = new Factory();
    const instance = pool(1, 10, factory);
    const done = instance.run('a', { weight: 0 });
    expect(instance.running).toBe(1);
    expect(instance.load).toBe(0);
    result(worker(factory, 0), 'A');
    await expect(done).resolves.toBe('A');
  });
});

describe('a pool with a capacity', () => {
  it('runs jobs side by side while their weights add up to the capacity, at most', async () => {
    const factory = new Factory();
    const instance = pool(3, 10, factory);
    const a = instance.run('a', { weight: 4 });
    const b = instance.run('b', { weight: 6 });
    expect(instance.running).toBe(2);
    expect(instance.load).toBe(10);
    // One more of any weight has to wait, though a worker is free.
    const c = instance.run('c', { weight: 1 });
    expect(instance.running).toBe(2);
    expect(instance.queued).toBe(1);
    expect(factory.workers).toHaveLength(2);
    result(worker(factory, 0), 'A');
    await a;
    expect(instance.running).toBe(2);
    expect(instance.load).toBe(7);
    expect(inputs(worker(factory, 0))).toEqual(['a', 'c']);
    result(worker(factory, 1), 'B');
    result(worker(factory, 0), 'C');
    await Promise.all([b, c]);
    expect(instance.load).toBe(0);
  });

  it('holds back a job that would go one over the capacity', () => {
    const factory = new Factory();
    const instance = pool(2, 10, factory);
    void instance.run('a', { weight: 6 });
    void instance.run('b', { weight: 5 });
    expect(instance.running).toBe(1);
    expect(instance.queued).toBe(1);
    expect(instance.load).toBe(6);
  });

  it('runs a job that is heavier than the capacity alone, and nothing next to it', async () => {
    const factory = new Factory();
    const instance = pool(3, 10, factory);
    const big = instance.run('big', { weight: 50 });
    const small = instance.run('small', { weight: 1 });
    expect(instance.running).toBe(1);
    expect(instance.queued).toBe(1);
    result(worker(factory, 0), 'BIG');
    await big;
    // The small one ran on the freed worker; nothing was started for it.
    expect(factory.workers).toHaveLength(1);
    expect(inputs(worker(factory, 0))).toEqual(['big', 'small']);
    result(worker(factory, 0), 'SMALL');
    await small;
  });

  it('does not start a job next to a running one that is heavier than the capacity, whatever it weighs', () => {
    const factory = new Factory();
    const instance = pool(3, 10, factory);
    void instance.run('big', { weight: 11 });
    void instance.run('small', { weight: 0.5 });
    expect(instance.running).toBe(1);
    expect(instance.queued).toBe(1);
  });

  it('lets a job of weight 0 start next to anything, even a job over the capacity', async () => {
    const factory = new Factory();
    const instance = pool(2, 10, factory);
    void instance.run('big', { weight: 50 });
    const header = instance.run('header', { weight: 0 });
    expect(instance.running).toBe(2);
    expect(instance.queued).toBe(0);
    result(worker(factory, 1), 'H');
    await expect(header).resolves.toBe('H');
  });

  it('starts a job that waits when the heavy one next to it is done, then holds the next heavy one', async () => {
    const factory = new Factory();
    const instance = pool(2, 10, factory);
    const a = instance.run('a', { weight: 8 });
    const b = instance.run('b', { weight: 8 });
    const c = instance.run('c', { weight: 8 });
    expect(instance.running).toBe(1);
    expect(instance.queued).toBe(2);
    result(worker(factory, 0), 'A');
    await a;
    expect(inputs(worker(factory, 0))).toEqual(['a', 'b']);
    expect(instance.queued).toBe(1);
    result(worker(factory, 0), 'B');
    await b;
    expect(inputs(worker(factory, 0))).toEqual(['a', 'b', 'c']);
    result(worker(factory, 0), 'C');
    await c;
    expect(factory.workers).toHaveLength(1);
  });

  it('lets a small job pass one that has to wait, and runs the heavy one as soon as the room is there', async () => {
    const factory = new Factory();
    const instance = pool(3, 10, factory);
    const a = instance.run('a', { weight: 6 });
    const heavy = instance.run('heavy', { weight: 6 });
    const small = instance.run('small', { weight: 3 });
    // The heavy one waits, the small one does not queue behind it.
    expect(instance.running).toBe(2);
    expect(instance.queued).toBe(1);
    expect(inputs(worker(factory, 1))).toEqual(['small']);
    result(worker(factory, 1), 'S');
    await small;
    expect(instance.queued).toBe(1);
    result(worker(factory, 0), 'A');
    await a;
    expect(inputs(worker(factory, 0))).toEqual(['a', 'heavy']);
    expect(instance.queued).toBe(0);
    result(worker(factory, 0), 'H');
    await heavy;
  });

  it('keeps first-in-first-out among the jobs that wait for the same room', async () => {
    const factory = new Factory();
    const instance = pool(2, 10, factory);
    const a = instance.run('a', { weight: 10 });
    const b = instance.run('b', { weight: 10 });
    const c = instance.run('c', { weight: 10 });
    result(worker(factory, 0), 'A');
    await a;
    expect(inputs(worker(factory, 0))).toEqual(['a', 'b']);
    result(worker(factory, 0), 'B');
    await b;
    expect(inputs(worker(factory, 0))).toEqual(['a', 'b', 'c']);
    result(worker(factory, 0), 'C');
    await c;
  });

  it('starts waiting jobs again when a running one fails, is cancelled or its worker dies', async () => {
    const factory = new Factory();
    const instance = pool(2, 10, factory);
    const first = track(instance.run('a', { weight: 10 }));
    const waiting = track(instance.run('b', { weight: 10 }));
    expect(instance.queued).toBe(1);
    worker(factory, 0).emit('error', { message: 'out of memory' });
    await flush();
    expect(first.state()).toBe('rejected');
    expect(first.value()).toBeInstanceOf(WorkerCrashError);
    // The dead worker is replaced for the waiting job.
    expect(instance.queued).toBe(0);
    expect(instance.running).toBe(1);
    expect(instance.load).toBe(10);
    result(worker(factory, 1), 'B');
    await flush();
    expect(waiting.state()).toBe('resolved');

    const controller = new AbortController();
    const running = track(instance.run('c', { weight: 10, signal: controller.signal }));
    const after = track(instance.run('d', { weight: 10 }));
    expect(instance.queued).toBe(1);
    controller.abort();
    await flush();
    expect(running.state()).toBe('rejected');
    expect(after.state()).toBe('pending');
    expect(instance.queued).toBe(0);
    expect(instance.running).toBe(1);
  });

  it('rejects the job at the front of the queue when no worker can be started, and goes on with the next', async () => {
    const factory = new Factory();
    const instance = pool(2, 10, factory);
    factory.failCreate = new Error('blocked');
    const broken = track(instance.run('a', { weight: 1 }));
    await flush();
    expect(broken.state()).toBe('rejected');
    expect(broken.value()).toEqual(new WorkerCrashError('could not start a worker: blocked'));
    factory.failCreate = undefined;
    const fine = instance.run('b', { weight: 1 });
    result(worker(factory, 0), 'B');
    await expect(fine).resolves.toBe('B');
  });

  it('fails the job that cannot start, not the one that waits for room behind it', async () => {
    const factory = new Factory();
    const instance = pool(2, 10, factory);
    const first = instance.run('a', { weight: 8 });
    const waiting = track(instance.run('b', { weight: 8 }));
    factory.failCreate = new Error('blocked');
    const small = track(instance.run('c', { weight: 1 }));
    await flush();
    expect(small.state()).toBe('rejected');
    expect(waiting.state()).toBe('pending');
    expect(instance.queued).toBe(1);
    factory.failCreate = undefined;
    result(worker(factory, 0), 'A');
    await first;
    expect(inputs(worker(factory, 0))).toEqual(['a', 'b']);
  });

  it('forgets the weight of a terminated pool', async () => {
    const factory = new Factory();
    const instance = pool(2, 10, factory);
    const jobs = [instance.run('a', { weight: 6 }), instance.run('b', { weight: 6 })].map(track);
    instance.terminate();
    await flush();
    expect(jobs.map((job) => job.state())).toEqual(['rejected', 'rejected']);
    expect(instance.load).toBe(0);
  });
});
