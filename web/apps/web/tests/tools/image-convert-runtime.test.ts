import { afterEach, describe, expect, it, vi } from 'vitest';
import { MAX_SIDE } from '../../src/images/limits.ts';
import type { Raster } from '../../src/images/raster.ts';
import {
  convertImageFile,
  inspectImageFile,
  type ConvertRunner,
} from '../../src/tools/image-convert/client.ts';
import type { ConvertDeps } from '../../src/tools/image-convert/convert.ts';
import { createConvertPool, POOL_SIZE } from '../../src/tools/image-convert/pool.ts';
import { createConvertTask, isConvertJob, transferOf } from '../../src/tools/image-convert/task.ts';
import type {
  ConvertJob,
  ConvertResult,
  ConvertSettings,
} from '../../src/tools/image-convert/types.ts';
import { png } from '../image-fixtures.ts';
import { pngOf } from '../metadata-builders.ts';
import { flat } from '../raster-helpers.ts';
import { talkToWorkerDetailed } from '../worker-entry.ts';

const blob = new Blob(['x']);
const settings: ConvertSettings = {
  format: 'avif',
  quality: 60,
  optimisePng: true,
  keep: { author: false, copyright: false },
};

afterEach(() => {
  vi.unstubAllGlobals();
});

describe('isConvertJob', () => {
  it('takes both kinds of job, with and without a comparison', () => {
    expect(isConvertJob({ kind: 'inspect', file: blob })).toBe(true);
    expect(isConvertJob({ kind: 'convert', file: blob, settings, compare: null })).toBe(true);
    expect(isConvertJob({ kind: 'convert', file: blob, settings, compare: 1 })).toBe(true);
    expect(isConvertJob({ kind: 'convert', file: blob, settings, compare: 1024 })).toBe(true);
    expect(isConvertJob({ kind: 'convert', file: blob, settings, compare: MAX_SIDE })).toBe(true);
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
      { kind: 'convert', file: blob },
      { kind: 'convert', file: 'x', settings, compare: null },
    ];
    for (const value of refused) {
      expect(isConvertJob(value), JSON.stringify(value)).toBe(false);
    }
  });

  it('checks the comparison size: null or a whole number from 1 to the longest side', () => {
    const job = (compare: unknown): unknown => ({ kind: 'convert', file: blob, settings, compare });
    for (const compare of [undefined, 0, -1, MAX_SIDE + 1, 1.5, '1024', Number.NaN, Infinity, {}]) {
      expect(isConvertJob(job(compare)), JSON.stringify(compare)).toBe(false);
    }
  });

  it('checks every part of the settings', () => {
    const job = (changes: Record<string, unknown>): unknown => ({
      kind: 'convert',
      file: blob,
      settings: { ...settings, ...changes },
      compare: null,
    });
    const accepted: Record<string, unknown>[] = [
      { format: 'same' },
      { format: 'png' },
      { format: 'jpeg' },
      { format: 'webp' },
      { format: 'avif' },
      { quality: 1 },
      { quality: 100 },
      { optimisePng: false },
      { keep: { author: true, copyright: false } },
      { keep: { author: false, copyright: true } },
    ];
    for (const changes of accepted) {
      expect(isConvertJob(job(changes)), JSON.stringify(changes)).toBe(true);
    }
    const refused: Record<string, unknown>[] = [
      { format: 'gif' },
      { format: 'bmp' },
      { format: undefined },
      { format: 'AVIF' },
      { quality: 0 },
      { quality: 101 },
      { quality: 50.5 },
      { quality: '60' },
      { quality: undefined },
      { optimisePng: undefined },
      { optimisePng: 1 },
      { optimisePng: 'yes' },
      { keep: undefined },
      { keep: null },
      { keep: true },
      { keep: {} },
      { keep: { author: true } },
      { keep: { copyright: true } },
      { keep: { author: 'yes', copyright: true } },
      { keep: { author: true, copyright: 1 } },
    ];
    for (const changes of refused) {
      expect(isConvertJob(job(changes)), JSON.stringify(changes)).toBe(false);
    }
    expect(isConvertJob({ kind: 'convert', file: blob, settings: null, compare: null })).toBe(
      false,
    );
    expect(isConvertJob({ kind: 'convert', file: blob, settings: 'x', compare: null })).toBe(false);
  });
});

describe('createConvertTask', () => {
  const raster = flat(4, 2, [9, 8, 7, 255]);
  const decode = vi.fn((): Promise<Raster> => Promise.resolve(raster));
  const encode = vi.fn((shaped: Raster): Promise<Blob> =>
    Promise.resolve(new Blob([pngOf(shaped)])),
  );
  const encodeAvif = vi.fn((): Promise<Uint8Array<ArrayBuffer>> =>
    Promise.resolve(new Uint8Array([1, 2])),
  );
  const optimisePng = vi.fn((bytes: Uint8Array): Promise<Uint8Array<ArrayBuffer>> =>
    Promise.resolve(new Uint8Array(bytes)),
  );
  const deps: ConvertDeps = { decode, encode, encodeAvif, optimisePng };
  const task = createConvertTask(deps);

  it('runs an inspect job without any codec', async () => {
    decode.mockClear();
    const result = await task(
      { kind: 'inspect', file: new Blob([png(4, 2)]) },
      { progress: vi.fn() },
    );
    expect(result).toEqual({ kind: 'inspect', ok: true, format: 'png', width: 4, height: 2 });
    expect(decode).not.toHaveBeenCalled();
  });

  it('runs a convert job with the codecs and reports its progress', async () => {
    const progress = vi.fn();
    const result = await task(
      {
        kind: 'convert',
        file: new Blob([png(4, 2)]),
        settings: {
          format: 'avif',
          quality: 50,
          optimisePng: false,
          keep: { author: false, copyright: false },
        },
        compare: null,
      },
      { progress },
    );
    expect(result).toMatchObject({
      kind: 'convert',
      ok: true,
      format: 'avif',
      width: 4,
      height: 2,
    });
    expect(encodeAvif).toHaveBeenCalledWith(raster, 50);
    expect(progress.mock.calls).toEqual([
      [1, 3],
      [2, 3],
      [3, 3],
    ]);
  });
});

describe('transferOf', () => {
  const comparison = {
    original: flat(2, 2, [0, 0, 0, 255]),
    result: flat(2, 2, [1, 1, 1, 255]),
    difference: flat(2, 2, [2, 2, 2, 255]),
    psnr: 30,
  };

  it('moves the three pictures of a finished comparison and nothing else', () => {
    expect(
      transferOf({
        kind: 'convert',
        ok: true,
        blob,
        format: 'png',
        width: 2,
        height: 2,
        crc32: 0,
        kept: {},
        comparison,
      }),
    ).toEqual([
      comparison.original.data.buffer,
      comparison.result.data.buffer,
      comparison.difference.data.buffer,
    ]);
    const plain = {
      kind: 'convert',
      ok: true,
      blob,
      format: 'png',
      width: 1,
      height: 1,
      crc32: 0,
      kept: {},
    } as const;
    expect(transferOf(plain)).toEqual([]);
    expect(transferOf({ ...plain, comparison: undefined })).toEqual([]);
    expect(transferOf({ kind: 'convert', ok: false, issue: 'failed' })).toEqual([]);
    expect(transferOf({ kind: 'inspect', ok: false, issue: 'failed' })).toEqual([]);
    expect(transferOf({ kind: 'inspect', ok: true, format: 'png', width: 1, height: 1 })).toEqual(
      [],
    );
  });
});

describe('client', () => {
  type Kind = 'inspect' | 'convert';
  const answers: Record<Kind, ConvertResult> = {
    inspect: { kind: 'inspect', ok: true, format: 'png', width: 3, height: 2 },
    convert: { kind: 'convert', ok: false, issue: 'failed' },
  };

  function runnerAnswering(kind: Kind): { runner: ConvertRunner; run: ReturnType<typeof vi.fn> } {
    const run = vi.fn(
      (_job: ConvertJob, options?: Parameters<ConvertRunner['run']>[1]): Promise<ConvertResult> => {
        options?.onProgress?.({ completed: 2, total: 3 });
        return Promise.resolve(answers[kind]);
      },
    );
    return { runner: { run, terminate: vi.fn() }, run };
  }

  it('sends each call as the matching job and hands back the answer', async () => {
    const inspect = runnerAnswering('inspect');
    expect(await inspectImageFile(inspect.runner, blob)).toBe(answers.inspect);
    expect(inspect.run.mock.calls[0]?.[0]).toEqual({ kind: 'inspect', file: blob });
    const convert = runnerAnswering('convert');
    expect(await convertImageFile(convert.runner, blob, settings, 512)).toBe(answers.convert);
    expect(convert.run.mock.calls[0]?.[0]).toEqual({
      kind: 'convert',
      file: blob,
      settings,
      compare: 512,
    });
    await convertImageFile(convert.runner, blob, settings, null);
    expect(convert.run.mock.calls[1]?.[0]).toEqual({
      kind: 'convert',
      file: blob,
      settings,
      compare: null,
    });
  });

  it('passes the abort signal on and reports progress as two numbers', async () => {
    const { runner, run } = runnerAnswering('convert');
    const progress = vi.fn();
    const { signal } = new AbortController();
    await convertImageFile(runner, blob, settings, null, { signal, onProgress: progress });
    expect(run.mock.calls[0]?.[1]).toMatchObject({ signal });
    expect(progress).toHaveBeenCalledWith(2, 3);
    // No progress callback: nothing breaks.
    await convertImageFile(runner, blob, settings, null);
    await inspectImageFile(runnerAnswering('inspect').runner, blob, { signal });
  });

  it('refuses an answer of another kind than the job', async () => {
    await expect(inspectImageFile(runnerAnswering('convert').runner, blob)).rejects.toThrow(
      /inspect job/,
    );
    await expect(
      convertImageFile(runnerAnswering('inspect').runner, blob, settings, null),
    ).rejects.toThrow(/convert job/);
  });

  it('lets a failure of the runner through', async () => {
    const runner: ConvertRunner = {
      run: () => Promise.reject(new Error('worker died')),
      terminate: vi.fn(),
    };
    await expect(inspectImageFile(runner, blob)).rejects.toThrow('worker died');
    await expect(convertImageFile(runner, blob, settings, null)).rejects.toThrow('worker died');
  });
});

describe('worker.ts', () => {
  it('answers an inspect job and refuses one that is not a job', async () => {
    const file = new Blob([png(4, 2)]);
    const replies = await talkToWorkerDetailed(
      () => import('../../src/tools/image-convert/worker.ts'),
      [
        { type: 'run', id: 1, input: { kind: 'inspect', file } },
        { type: 'run', id: 2, input: { kind: 'inspect', file: 'nope' } },
        {
          type: 'run',
          id: 3,
          input: { kind: 'convert', file, settings: { ...settings, quality: 0 }, compare: null },
        },
      ],
    );
    const byId = (id: number): { message: unknown; transfer: readonly unknown[] | undefined } =>
      replies.find((reply) => (reply.message as { id?: number }).id === id) as {
        message: unknown;
        transfer: readonly unknown[] | undefined;
      };
    expect(byId(1).message).toEqual({
      type: 'result',
      id: 1,
      output: { kind: 'inspect', ok: true, format: 'png', width: 4, height: 2 },
    });
    for (const id of [2, 3]) {
      expect(byId(id).message).toEqual({
        type: 'error',
        id,
        message: 'the worker received input it cannot work with',
      });
    }
  });

  it('converts with the browser codec and takes both WebAssembly codecs from their own chunks, on first use', async () => {
    const bytes = pngOf(flat(4, 2, [255, 255, 255, 255]));
    vi.stubGlobal(
      'ImageData',
      class {
        constructor(
          readonly data: Uint8ClampedArray,
          readonly width: number,
          readonly height: number,
        ) {}
      },
    );
    vi.stubGlobal('createImageBitmap', () =>
      Promise.resolve({ width: 4, height: 2, close: vi.fn() }),
    );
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
            fillStyle: '',
            fillRect: (): void => undefined,
            drawImage: (): void => undefined,
            putImageData: (): void => undefined,
            getImageData: (_x: number, _y: number, width: number, height: number): object => ({
              data: new Uint8ClampedArray(width * height * 4).fill(255),
            }),
          };
        }
        convertToBlob(): Promise<Blob> {
          return Promise.resolve(new Blob([bytes], { type: 'image/png' }));
        }
      },
    );
    const avif = vi.fn((): Promise<Uint8Array<ArrayBuffer>> =>
      Promise.resolve(new Uint8Array([7, 7])),
    );
    const optimise = vi.fn((input: Uint8Array): Promise<Uint8Array<ArrayBuffer>> =>
      Promise.resolve(new Uint8Array(input)),
    );
    vi.doMock('../../src/images/avif-encoder.ts', () => ({ encodeAvif: avif }));
    vi.doMock('../../src/images/png-optimiser.ts', () => ({ optimisePng: optimise }));
    try {
      const file = new Blob([png(4, 2)]);
      const job = (settings: ConvertSettings, compare: number | null): unknown => ({
        kind: 'convert',
        file,
        settings,
        compare,
      });
      const replies = await talkToWorkerDetailed(
        () => import('../../src/tools/image-convert/worker.ts'),
        [
          {
            type: 'run',
            id: 1,
            input: job(
              {
                format: 'png',
                quality: 80,
                optimisePng: true,
                keep: { author: false, copyright: false },
              },
              4,
            ),
          },
          {
            type: 'run',
            id: 2,
            input: job(
              {
                format: 'avif',
                quality: 60,
                optimisePng: false,
                keep: { author: false, copyright: false },
              },
              null,
            ),
          },
          {
            type: 'run',
            id: 3,
            input: job(
              {
                format: 'png',
                quality: 80,
                optimisePng: false,
                keep: { author: false, copyright: false },
              },
              null,
            ),
          },
        ],
        12,
      );
      const result = (id: number): { message: unknown; transfer: readonly unknown[] | undefined } =>
        replies.find((reply) => {
          const message = reply.message as { type?: string; id?: number };
          return message.type === 'result' && message.id === id;
        }) as { message: unknown; transfer: readonly unknown[] | undefined };
      expect(result(1).message).toMatchObject({
        output: { kind: 'convert', ok: true, format: 'png', width: 4, height: 2 },
      });
      // The three pictures of the comparison move instead of being copied.
      expect(result(1).transfer).toHaveLength(3);
      expect(result(2).message).toMatchObject({ output: { ok: true, format: 'avif' } });
      expect(result(2).transfer).toEqual([]);
      expect(result(3).message).toMatchObject({ output: { ok: true, format: 'png' } });
      expect(avif).toHaveBeenCalledTimes(1);
      // Only the job that asked for it ran the optimiser.
      expect(optimise).toHaveBeenCalledTimes(1);
    } finally {
      vi.doUnmock('../../src/images/avif-encoder.ts');
      vi.doUnmock('../../src/images/png-optimiser.ts');
    }
  });
});

describe('createConvertPool', () => {
  it('starts its workers from worker.ts as modules, as many as POOL_SIZE', () => {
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
    const pool = createConvertPool();
    for (let job = 0; job < POOL_SIZE + 2; job += 1) {
      void pool.run({ kind: 'inspect', file: blob }).catch(() => undefined);
    }
    pool.terminate();
    expect(created).toHaveLength(POOL_SIZE);
    for (const worker of created) {
      expect(worker.url.pathname.endsWith('/image-convert/worker.ts')).toBe(true);
      expect(worker.options).toEqual({ type: 'module' });
    }
    expect(POOL_SIZE).toBe(2);
  });
});
