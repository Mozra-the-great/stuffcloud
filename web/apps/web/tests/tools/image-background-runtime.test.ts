import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { MAX_SIDE } from '../../src/images/limits.ts';
import type { Raster } from '../../src/images/raster.ts';
import {
  cutBackground,
  inspectCutFile,
  previewCutFile,
  type CutRunner,
} from '../../src/tools/image-background/client.ts';
import {
  DOWNLOAD_BYTES,
  EDGES,
  MODEL_BYTES,
  MODEL_SIDE,
  RUNTIME_BYTES,
  STEPS,
} from '../../src/tools/image-background/limits.ts';
import { createCutPool, POOL_SIZE } from '../../src/tools/image-background/pool.ts';
import type { Segmenter } from '../../src/tools/image-background/segmenter.ts';
import { createCutTask, isCutJob, transferOf } from '../../src/tools/image-background/task.ts';
import type { CutJob, CutResult } from '../../src/tools/image-background/types.ts';
import { png } from '../image-fixtures.ts';
import { pngOf } from '../metadata-builders.ts';
import { bytesOf, MODEL_PATH, RUNTIME_PATH } from '../model-helpers.ts';
import { flat } from '../raster-helpers.ts';
import { talkToWorkerDetailed } from '../worker-entry.ts';

const blob = new Blob(['x']);
const settings = { edges: 'soft' } as const;

afterEach(() => {
  vi.unstubAllGlobals();
});

describe('isCutJob', () => {
  it('takes the three kinds of job', () => {
    expect(isCutJob({ kind: 'inspect', file: blob })).toBe(true);
    expect(isCutJob({ kind: 'preview', file: blob, maxSide: 1024 })).toBe(true);
    expect(isCutJob({ kind: 'preview', file: blob, maxSide: 1 })).toBe(true);
    expect(isCutJob({ kind: 'preview', file: blob, maxSide: MAX_SIDE })).toBe(true);
    for (const edges of EDGES) {
      expect(isCutJob({ kind: 'cut', file: blob, settings: { edges } })).toBe(true);
    }
  });

  it('refuses a job that is not an object with a file and a known kind and settings', () => {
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
      { kind: 'preview', file: blob },
      { kind: 'preview', file: blob, maxSide: 0 },
      { kind: 'preview', file: blob, maxSide: MAX_SIDE + 1 },
      { kind: 'preview', file: blob, maxSide: 1.5 },
      { kind: 'preview', file: blob, maxSide: '1024' },
      { kind: 'cut', file: blob },
      { kind: 'cut', file: blob, settings: null },
      { kind: 'cut', file: blob, settings: 'soft' },
      { kind: 'cut', file: blob, settings: {} },
      { kind: 'cut', file: blob, settings: { edges: 'hard' } },
      { kind: 'cut', file: blob, settings: { edges: undefined } },
    ];
    for (const job of refused) {
      expect(isCutJob(job), JSON.stringify(job)).toBe(false);
    }
  });
});

describe('createCutTask', () => {
  const raster = flat(4, 2, [9, 8, 7, 255]);
  const decode = vi.fn((): Promise<Raster> => Promise.resolve(raster));
  const encode = vi.fn((shaped: Raster): Promise<Blob> =>
    Promise.resolve(new Blob([pngOf(shaped)])),
  );
  const segmenter: Segmenter = {
    ready: () => true,
    load: vi.fn(),
    run: vi.fn(() => Promise.resolve(new Float32Array(MODEL_SIDE * MODEL_SIDE).fill(1))),
  };
  const task = createCutTask({ decode, encode, segmenter });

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

  it('runs a preview job with the decoder only', async () => {
    const result = await task(
      { kind: 'preview', file: new Blob([png(4, 2)]), maxSide: 2 },
      { progress: vi.fn() },
    );
    expect(result).toMatchObject({ kind: 'preview', ok: true, width: 4, height: 2 });
    expect(encode).not.toHaveBeenCalled();
  });

  it('runs a cut job with decoder, model and encoder and reports its progress', async () => {
    const progress = vi.fn();
    const result = await task({ kind: 'cut', file: new Blob([png(4, 2)]), settings }, { progress });
    expect(result).toMatchObject({ kind: 'cut', ok: true, width: 4, height: 2 });
    expect(encode).toHaveBeenCalledTimes(1);
    expect(progress).toHaveBeenCalledTimes(STEPS);
  });
});

describe('transferOf', () => {
  it('moves the pixels of a finished preview or cut and nothing else', () => {
    const picture = flat(2, 2, [0, 0, 0, 255]);
    expect(transferOf({ kind: 'preview', ok: true, raster: picture, width: 2, height: 2 })).toEqual(
      [picture.data.buffer],
    );
    expect(
      transferOf({ kind: 'cut', ok: true, blob, width: 4, height: 4, preview: picture }),
    ).toEqual([picture.data.buffer]);
    expect(transferOf({ kind: 'preview', ok: false, issue: 'failed' })).toEqual([]);
    expect(transferOf({ kind: 'cut', ok: false, issue: 'model-unavailable' })).toEqual([]);
    expect(transferOf({ kind: 'inspect', ok: false, issue: 'failed' })).toEqual([]);
    expect(transferOf({ kind: 'inspect', ok: true, format: 'png', width: 1, height: 1 })).toEqual(
      [],
    );
  });
});

describe('client', () => {
  type Kind = 'inspect' | 'preview' | 'cut';
  const answers: Record<Kind, CutResult> = {
    inspect: { kind: 'inspect', ok: true, format: 'png', width: 3, height: 2 },
    preview: { kind: 'preview', ok: true, raster: flat(1, 1, [0, 0, 0, 255]), width: 3, height: 2 },
    cut: { kind: 'cut', ok: false, issue: 'failed' },
  };

  function runnerAnswering(kind: Kind): { runner: CutRunner; run: ReturnType<typeof vi.fn> } {
    const run = vi.fn(
      (_job: CutJob, options?: Parameters<CutRunner['run']>[1]): Promise<CutResult> => {
        options?.onProgress?.({ completed: 2, total: 4 });
        return Promise.resolve(answers[kind]);
      },
    );
    return { runner: { run, terminate: vi.fn() }, run };
  }

  it('sends each call as the matching job and hands back the answer', async () => {
    const inspect = runnerAnswering('inspect');
    expect(await inspectCutFile(inspect.runner, blob)).toBe(answers.inspect);
    expect(inspect.run.mock.calls[0]?.[0]).toEqual({ kind: 'inspect', file: blob });
    const preview = runnerAnswering('preview');
    expect(await previewCutFile(preview.runner, blob, 512)).toBe(answers.preview);
    expect(preview.run.mock.calls[0]?.[0]).toEqual({ kind: 'preview', file: blob, maxSide: 512 });
    const cut = runnerAnswering('cut');
    expect(await cutBackground(cut.runner, blob, settings)).toBe(answers.cut);
    expect(cut.run.mock.calls[0]?.[0]).toEqual({ kind: 'cut', file: blob, settings });
  });

  it('passes the abort signal on and reports progress as two numbers', async () => {
    const { runner, run } = runnerAnswering('cut');
    const progress = vi.fn();
    const { signal } = new AbortController();
    await cutBackground(runner, blob, settings, { signal, onProgress: progress });
    expect(run.mock.calls[0]?.[1]).toMatchObject({ signal });
    expect(progress).toHaveBeenCalledWith(2, 4);
    await cutBackground(runner, blob, settings);
  });

  it('refuses an answer of another kind than the job', async () => {
    await expect(inspectCutFile(runnerAnswering('cut').runner, blob)).rejects.toThrow(
      /inspect job/,
    );
    await expect(previewCutFile(runnerAnswering('inspect').runner, blob, 1)).rejects.toThrow(
      /preview job/,
    );
    await expect(cutBackground(runnerAnswering('preview').runner, blob, settings)).rejects.toThrow(
      /cut job/,
    );
  });

  it('lets a failure of the runner through', async () => {
    const runner: CutRunner = {
      run: () => Promise.reject(new Error('worker died')),
      terminate: vi.fn(),
    };
    await expect(inspectCutFile(runner, blob)).rejects.toThrow('worker died');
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
    const pool = createCutPool();
    for (let n = 0; n < 3; n += 1) {
      void pool.run({ kind: 'inspect', file: blob }).catch(() => undefined);
    }
    pool.terminate();
    expect(POOL_SIZE).toBe(2);
    expect(created).toHaveLength(2);
    for (const { url, options } of created) {
      expect(url.pathname.endsWith('/image-background/worker.ts')).toBe(true);
      expect(options).toEqual({ type: 'module' });
    }
  });
});

class FakeBitmap {
  readonly width = 8;
  readonly height = 6;
  close = vi.fn();
}

function stubBrowser(): void {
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
          putImageData: (): void => undefined,
          getImageData: (_x: number, _y: number, width: number, height: number): object => ({
            data: new Uint8ClampedArray(width * height * 4).fill(255),
          }),
        };
      }
      convertToBlob(): Promise<Blob> {
        const data = new Uint8ClampedArray(8 * 6 * 4).fill(255);
        return Promise.resolve(
          new Blob([pngOf({ width: 8, height: 6, data })], { type: 'image/png' }),
        );
      }
    },
  );
}

describe('worker.ts', () => {
  it('answers an inspect job, refuses a bad one, and moves the pixels of a preview', async () => {
    stubBrowser();
    const file = new Blob([png(8, 6)]);
    const replies = await talkToWorkerDetailed(
      () => import('../../src/tools/image-background/worker.ts'),
      [
        { type: 'run', id: 1, input: { kind: 'inspect', file } },
        { type: 'run', id: 2, input: { kind: 'inspect', file: 'nope' } },
        { type: 'run', id: 3, input: { kind: 'preview', file, maxSide: 4 } },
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
      output: { kind: 'inspect', ok: true, format: 'png', width: 8, height: 6 },
    });
    expect(byId(2).message).toMatchObject({ type: 'error', id: 2 });
    expect(byId(3).message).toMatchObject({
      type: 'result',
      id: 3,
      output: { kind: 'preview', ok: true },
    });
    expect(byId(3).transfer).toHaveLength(1);
  });

  it('cuts a picture with the real model: downloads it from its own origin, reports the bytes, and answers with a PNG', async () => {
    stubBrowser();
    const requested: string[] = [];
    vi.stubGlobal('fetch', (url: string, init: { method: string; credentials: string }) => {
      requested.push(`${init.method} ${init.credentials} ${new URL(url).pathname}`);
      const bytes = url.includes('u2netp') ? bytesOf(MODEL_PATH) : bytesOf(RUNTIME_PATH);
      // Two pieces, so the progress has something to report between them.
      const half = Math.floor(bytes.length / 2);
      const body = new ReadableStream<Uint8Array>({
        start(controller) {
          controller.enqueue(bytes.subarray(0, half));
          controller.enqueue(bytes.subarray(half));
          controller.close();
        },
      });
      return Promise.resolve({ ok: true, status: 200, body });
    });
    vi.resetModules();
    const messages: {
      type: string;
      id: number;
      progress?: { completed: number; total: number };
      output?: unknown;
    }[] = [];
    let listener: ((event: { data?: unknown }) => void) | undefined;
    vi.stubGlobal('addEventListener', (type: string, handler: typeof listener): void => {
      if (type === 'message') {
        listener = handler;
      }
    });
    vi.stubGlobal('postMessage', (message: (typeof messages)[number]): void => {
      messages.push(message);
    });
    await import('../../src/tools/image-background/worker.ts');
    const file = new Blob([png(8, 6)]);
    listener?.({ data: { type: 'run', id: 9, input: { kind: 'cut', file, settings } } });
    await vi.waitFor(
      () => {
        expect(messages.some((message) => message.type !== 'progress')).toBe(true);
      },
      { timeout: 60_000, interval: 100 },
    );
    const last = messages.at(-1);
    expect(last).toMatchObject({ type: 'result', id: 9, output: { kind: 'cut', ok: true } });
    expect((last?.output as { blob: Blob }).blob.type).toBe('image/png');
    // Both files come from the app's own address, by a plain GET, without credentials, and the picture itself is never sent.
    expect(requested).toHaveLength(2);
    expect(requested.filter((line) => /^GET omit \/.*u2netp\.onnx$/.test(line))).toHaveLength(1);
    expect(
      requested.filter((line) => /^GET omit \/.*ort-wasm-simd-threaded\.wasm$/.test(line)),
    ).toHaveLength(1);
    const progress = messages
      .filter((message) => message.type === 'progress')
      .map((message) => message.progress);
    const total = STEPS + DOWNLOAD_BYTES;
    expect(progress.every((step) => step?.total === total)).toBe(true);
    expect(progress.some((step) => step?.completed === 1 + RUNTIME_BYTES)).toBe(true);
    expect(progress.at(-1)).toEqual({ completed: total, total });
    expect(MODEL_BYTES + RUNTIME_BYTES).toBe(DOWNLOAD_BYTES);
  }, 120_000);
});
