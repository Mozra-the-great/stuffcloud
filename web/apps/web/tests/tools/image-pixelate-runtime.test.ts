import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { Raster } from '../../src/images/raster.ts';
import {
  inspectPixelFile,
  renderPixelFile,
  savePixelFile,
  type PixelRunner,
} from '../../src/tools/image-pixelate/client.ts';
import {
  COLOUR_LIMITS,
  DITHERS,
  MAX_COLUMNS,
  MIN_COLUMNS,
  SCALES,
} from '../../src/tools/image-pixelate/limits.ts';
import { createPixelPool, POOL_SIZE } from '../../src/tools/image-pixelate/pool.ts';
import { createPixelTask, isPixelJob, transferOf } from '../../src/tools/image-pixelate/task.ts';
import type { PixelJob, PixelResult, PixelSettings } from '../../src/tools/image-pixelate/types.ts';
import { png } from '../image-fixtures.ts';
import { pngOf } from '../metadata-builders.ts';
import { flat } from '../raster-helpers.ts';
import { talkToWorkerDetailed } from '../worker-entry.ts';

const blob = new Blob(['x']);
const settings: PixelSettings = { columns: 32, colours: 16, dither: 'ordered', scale: 4 };

afterEach(() => {
  vi.unstubAllGlobals();
});

describe('limits of the settings', () => {
  it('offer a no-limit palette and powers of two, the three dithers and the five scales', () => {
    expect(COLOUR_LIMITS).toEqual([0, 2, 4, 8, 16, 32, 64, 128, 256]);
    expect(DITHERS).toEqual(['none', 'ordered', 'diffusion']);
    expect(SCALES).toEqual([1, 2, 4, 8, 16, 'original']);
    expect([MIN_COLUMNS, MAX_COLUMNS]).toEqual([2, 512]);
  });
});

describe('isPixelJob', () => {
  const render = (changes: Record<string, unknown>): unknown => ({
    kind: 'render',
    file: blob,
    settings: { ...settings, ...changes },
  });

  it('takes the three kinds of job', () => {
    expect(isPixelJob({ kind: 'inspect', file: blob })).toBe(true);
    expect(isPixelJob({ kind: 'render', file: blob, settings })).toBe(true);
    expect(isPixelJob({ kind: 'save', file: blob, settings })).toBe(true);
  });

  it('takes the ends of every setting and refuses what is beyond them', () => {
    for (const changes of [
      { columns: MIN_COLUMNS },
      { columns: MAX_COLUMNS },
      ...COLOUR_LIMITS.map((colours) => ({ colours })),
      ...DITHERS.map((dither) => ({ dither })),
      ...SCALES.map((scale) => ({ scale })),
    ]) {
      expect(isPixelJob(render(changes)), JSON.stringify(changes)).toBe(true);
    }
    const refused: Record<string, unknown>[] = [
      { columns: MIN_COLUMNS - 1 },
      { columns: MAX_COLUMNS + 1 },
      { columns: 10.5 },
      { columns: '32' },
      { columns: undefined },
      { colours: 3 },
      { colours: -1 },
      { colours: 257 },
      { colours: '16' },
      { dither: 'random' },
      { dither: undefined },
      { scale: 3 },
      { scale: '4' },
      { scale: 'big' },
      { scale: undefined },
    ];
    for (const changes of refused) {
      expect(isPixelJob(render(changes)), JSON.stringify(changes)).toBe(false);
    }
  });

  it('refuses a job that is not an object with a file and a known kind', () => {
    const refused: unknown[] = [
      undefined,
      null,
      'job',
      7,
      {},
      { kind: 'inspect' },
      { kind: 'inspect', file: 'file' },
      { kind: 'other', file: blob },
      { file: blob },
      { kind: 'render', file: blob },
      { kind: 'render', file: blob, settings: null },
      { kind: 'render', file: blob, settings: 'big' },
      { kind: 'save', file: blob },
      { kind: 'save', file: blob, settings: { ...settings, columns: 1 } },
    ];
    for (const job of refused) {
      expect(isPixelJob(job)).toBe(false);
    }
  });
});

describe('createPixelTask', () => {
  const raster = flat(4, 2, [9, 8, 7, 255]);
  const decode = vi.fn((): Promise<Raster> => Promise.resolve(raster));
  const encode = vi.fn((shaped: Raster): Promise<Blob> =>
    Promise.resolve(new Blob([pngOf(shaped)])),
  );
  const task = createPixelTask({ decode, encode });

  beforeEach(() => {
    decode.mockClear();
    encode.mockClear();
  });

  it('runs an inspect job without the codec', async () => {
    const result = await task(
      { kind: 'inspect', file: new Blob([png(4, 2)]) },
      { progress: vi.fn() },
    );
    expect(result).toEqual({ kind: 'inspect', ok: true, format: 'png', width: 4, height: 2 });
    expect(decode).not.toHaveBeenCalled();
  });

  it('runs a render job with the decoder only', async () => {
    const result = await task(
      { kind: 'render', file: new Blob([png(4, 2)]), settings },
      { progress: vi.fn() },
    );
    expect(result).toMatchObject({ kind: 'render', ok: true, colours: 1 });
    expect(decode).toHaveBeenCalledTimes(1);
    expect(encode).not.toHaveBeenCalled();
  });

  it('runs a save job with decoder and encoder and reports its progress', async () => {
    const progress = vi.fn();
    const result = await task(
      { kind: 'save', file: new Blob([png(4, 2)]), settings },
      { progress },
    );
    expect(result).toMatchObject({ kind: 'save', ok: true, width: 16, height: 8 });
    expect(encode).toHaveBeenCalledTimes(1);
    expect(progress).toHaveBeenCalledTimes(3);
  });
});

describe('transferOf', () => {
  it('moves the pixels of a finished grid and nothing else', () => {
    const grid = flat(2, 2, [0, 0, 0, 255]);
    expect(transferOf({ kind: 'render', ok: true, grid, colours: 1 })).toEqual([grid.data.buffer]);
    expect(transferOf({ kind: 'render', ok: false, issue: 'failed' })).toEqual([]);
    expect(transferOf({ kind: 'inspect', ok: false, issue: 'failed' })).toEqual([]);
    expect(transferOf({ kind: 'inspect', ok: true, format: 'png', width: 1, height: 1 })).toEqual(
      [],
    );
    expect(transferOf({ kind: 'save', ok: false, issue: 'failed' })).toEqual([]);
    expect(transferOf({ kind: 'save', ok: true, blob, width: 1, height: 1, colours: 1 })).toEqual(
      [],
    );
  });
});

describe('client', () => {
  type Kind = 'inspect' | 'render' | 'save';
  const answers: Record<Kind, PixelResult> = {
    inspect: { kind: 'inspect', ok: true, format: 'png', width: 3, height: 2 },
    render: { kind: 'render', ok: true, grid: flat(1, 1, [0, 0, 0, 255]), colours: 1 },
    save: { kind: 'save', ok: false, issue: 'failed' },
  };

  function runnerAnswering(kind: Kind): { runner: PixelRunner; run: ReturnType<typeof vi.fn> } {
    const run = vi.fn(
      (_job: PixelJob, options?: Parameters<PixelRunner['run']>[1]): Promise<PixelResult> => {
        options?.onProgress?.({ completed: 2, total: 3 });
        return Promise.resolve(answers[kind]);
      },
    );
    return { runner: { run, terminate: vi.fn() }, run };
  }

  it('sends each call as the matching job and hands back the answer', async () => {
    const inspect = runnerAnswering('inspect');
    expect(await inspectPixelFile(inspect.runner, blob)).toBe(answers.inspect);
    expect(inspect.run.mock.calls[0]?.[0]).toEqual({ kind: 'inspect', file: blob });
    const render = runnerAnswering('render');
    expect(await renderPixelFile(render.runner, blob, settings)).toBe(answers.render);
    expect(render.run.mock.calls[0]?.[0]).toEqual({ kind: 'render', file: blob, settings });
    const save = runnerAnswering('save');
    expect(await savePixelFile(save.runner, blob, settings)).toBe(answers.save);
    expect(save.run.mock.calls[0]?.[0]).toEqual({ kind: 'save', file: blob, settings });
  });

  it('passes the abort signal on and reports progress as two numbers', async () => {
    const { runner, run } = runnerAnswering('save');
    const progress = vi.fn();
    const { signal } = new AbortController();
    await savePixelFile(runner, blob, settings, { signal, onProgress: progress });
    expect(run.mock.calls[0]?.[1]).toMatchObject({ signal });
    expect(progress).toHaveBeenCalledWith(2, 3);
    await savePixelFile(runner, blob, settings);
  });

  it('refuses an answer of another kind than the job', async () => {
    await expect(inspectPixelFile(runnerAnswering('save').runner, blob)).rejects.toThrow(
      /inspect job/,
    );
    await expect(
      renderPixelFile(runnerAnswering('inspect').runner, blob, settings),
    ).rejects.toThrow(/render job/);
    await expect(savePixelFile(runnerAnswering('render').runner, blob, settings)).rejects.toThrow(
      /save job/,
    );
  });

  it('lets a failure of the runner through', async () => {
    const runner: PixelRunner = {
      run: () => Promise.reject(new Error('worker died')),
      terminate: vi.fn(),
    };
    await expect(inspectPixelFile(runner, blob)).rejects.toThrow('worker died');
  });
});

describe('pool', () => {
  it('starts two workers from worker.ts as modules', () => {
    const created: { url: URL; options: WorkerOptions | undefined }[] = [];
    vi.stubGlobal(
      'Worker',
      class FakeWorker {
        readonly postMessage = vi.fn();
        readonly terminate = vi.fn();
        readonly addEventListener = vi.fn();
        constructor(url: URL, options?: WorkerOptions) {
          created.push({ url, options });
        }
      },
    );
    const pool = createPixelPool();
    for (let n = 0; n < 3; n += 1) {
      void pool.run({ kind: 'inspect', file: blob }).catch(() => undefined);
    }
    pool.terminate();
    expect(POOL_SIZE).toBe(2);
    expect(created).toHaveLength(2);
    for (const { url, options } of created) {
      expect(url.pathname.endsWith('/image-pixelate/worker.ts')).toBe(true);
      expect(options).toEqual({ type: 'module' });
    }
  });
});

describe('worker.ts', () => {
  it('answers an inspect job, refuses a bad one, and moves the pixels of a grid', async () => {
    class FakeBitmap {
      readonly width = 4;
      readonly height = 2;
      close = vi.fn();
    }
    vi.stubGlobal('createImageBitmap', () => Promise.resolve(new FakeBitmap()));
    vi.stubGlobal(
      'OffscreenCanvas',
      class {
        width: number;
        height: number;
        constructor(width: number, height: number) {
          this.width = width;
          this.height = height;
        }
        getContext(): object {
          return {
            drawImage: (): void => undefined,
            getImageData: (_x: number, _y: number, width: number, height: number): object => ({
              data: new Uint8ClampedArray(width * height * 4).fill(255),
            }),
          };
        }
      },
    );
    const file = new Blob([png(4, 2)]);
    const replies = await talkToWorkerDetailed(
      () => import('../../src/tools/image-pixelate/worker.ts'),
      [
        { type: 'run', id: 1, input: { kind: 'inspect', file } },
        { type: 'run', id: 2, input: { kind: 'inspect', file: 'nope' } },
        { type: 'run', id: 3, input: { kind: 'render', file, settings } },
      ],
    );
    const byId = (id: number): { message: unknown; transfer: readonly unknown[] | undefined } => {
      const found = replies.find((reply) => (reply.message as { id?: number }).id === id);
      if (found === undefined) {
        throw new Error(`no reply ${String(id)}`);
      }
      return found;
    };
    expect(byId(1).message).toEqual({
      type: 'result',
      id: 1,
      output: { kind: 'inspect', ok: true, format: 'png', width: 4, height: 2 },
    });
    expect(byId(2).message).toMatchObject({ type: 'error', id: 2 });
    const grid = byId(3);
    expect(grid.message).toMatchObject({
      type: 'result',
      id: 3,
      output: { kind: 'render', ok: true },
    });
    expect(grid.transfer).toHaveLength(1);
    expect(grid.transfer?.[0]).toBeInstanceOf(ArrayBuffer);
  });
});
