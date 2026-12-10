import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { FORMAT_INFO } from '../../src/images/formats.ts';
import {
  fitsTotalBytes,
  MAX_FILE_BYTES,
  MAX_FILES,
  MAX_TOTAL_BYTES,
} from '../../src/images/limits.ts';
import { uniqueNames } from '../../src/images/names.ts';
import { paintRaster } from '../../src/images/paint.ts';
import type { Raster } from '../../src/images/raster.ts';
import {
  editImageFile,
  inspectImageFile,
  previewImageFile,
  type EditRunner,
} from '../../src/tools/image-edit/client.ts';
import { createEditTask, isEditJob, transferOf } from '../../src/tools/image-edit/task.ts';
import { editedName, ZIP_NAME } from '../../src/tools/image-edit/names.ts';
import { createEditPool, POOL_CAPACITY, POOL_SIZE } from '../../src/tools/image-edit/pool.ts';
import type { EditJob, EditResult, EditSettings } from '../../src/tools/image-edit/types.ts';
import { MAX_PIXELS, MAX_SIDE } from '../../src/images/limits.ts';
import { png } from '../image-fixtures.ts';
import { flat, item } from '../raster-helpers.ts';
import { talkToWorkerDetailed } from '../worker-entry.ts';

const blob = new Blob(['x']);
const settings: EditSettings = {
  orientation: { turns: 1, mirrored: true },
  crop: { kind: 'rect', rect: { x: 1, y: 2, width: 3, height: 4 } },
  resize: { mode: 'pixels', width: 10, height: null, lock: true },
  format: 'webp',
  quality: 80,
};

afterEach(() => {
  vi.unstubAllGlobals();
});

describe('isEditJob', () => {
  it('takes the three kinds of job', () => {
    expect(isEditJob({ kind: 'inspect', file: blob })).toBe(true);
    expect(isEditJob({ kind: 'preview', file: blob, maxSide: 1024 })).toBe(true);
    expect(isEditJob({ kind: 'preview', file: blob, maxSide: 1 })).toBe(true);
    expect(isEditJob({ kind: 'preview', file: blob, maxSide: MAX_SIDE })).toBe(true);
    expect(isEditJob({ kind: 'edit', file: blob, settings })).toBe(true);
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
      { kind: 'preview', file: blob },
      { kind: 'preview', file: blob, maxSide: 0 },
      { kind: 'preview', file: blob, maxSide: MAX_SIDE + 1 },
      { kind: 'preview', file: blob, maxSide: 1.5 },
      { kind: 'preview', file: blob, maxSide: '1024' },
      { kind: 'edit', file: blob },
      { kind: 'edit', file: blob, settings: null },
      { kind: 'edit', file: blob, settings: 'x' },
    ];
    for (const value of refused) {
      expect(isEditJob(value), JSON.stringify(value)).toBe(false);
    }
  });

  it('checks every part of the settings', () => {
    const edit = (changes: Record<string, unknown>): unknown => ({
      kind: 'edit',
      file: blob,
      settings: { ...settings, ...changes },
    });
    const accepted: Record<string, unknown>[] = [
      { orientation: { turns: 0, mirrored: false } },
      { orientation: { turns: 3, mirrored: true } },
      { crop: { kind: 'none' } },
      // Whole pixels are made of it by `clampRect`, so a fraction is no reason to refuse the job.
      { crop: { kind: 'rect', rect: { x: 0.5, y: 0, width: 1.5, height: 1 } } },
      { crop: { kind: 'ratio', ratio: { width: 16, height: 9 } } },
      { crop: { kind: 'ratio', ratio: { width: 1, height: MAX_SIDE } } },
      { resize: { mode: 'none' } },
      { resize: { mode: 'percent', percent: 1 } },
      { resize: { mode: 'percent', percent: 1000 } },
      { resize: { mode: 'pixels', width: null, height: null, lock: false } },
      { resize: { mode: 'pixels', width: 1, height: MAX_SIDE, lock: false } },
      { format: 'same' },
      { format: 'png' },
      { format: 'jpeg' },
      { quality: 1 },
      { quality: 100 },
    ];
    for (const changes of accepted) {
      expect(isEditJob(edit(changes)), JSON.stringify(changes)).toBe(true);
    }
    const refused: Record<string, unknown>[] = [
      { orientation: undefined },
      { orientation: { turns: 4, mirrored: false } },
      { orientation: { turns: 1, mirrored: 'yes' } },
      { crop: undefined },
      { crop: 'none' },
      { crop: { kind: 'circle' } },
      { crop: { kind: 'circle', ratio: { width: 16, height: 9 } } },
      { crop: { kind: 'none-at-all', rect: { x: 0, y: 0, width: 1, height: 1 } } },
      { crop: { kind: 'rect', rect: { x: 0, y: 0, width: 1 } } },
      { crop: { kind: 'rect', rect: { x: 0, y: 0, width: Number.NaN, height: 1 } } },
      { crop: { kind: 'rect', rect: { x: 0, y: 0, width: 1, height: Infinity } } },
      { crop: { kind: 'rect', rect: { x: '0', y: 0, width: 1, height: 1 } } },
      { crop: { kind: 'rect', rect: null } },
      { crop: { kind: 'ratio' } },
      { crop: { kind: 'ratio', ratio: null } },
      { crop: { kind: 'ratio', ratio: { width: 0, height: 9 } } },
      { crop: { kind: 'ratio', ratio: { width: 16, height: 0 } } },
      { crop: { kind: 'ratio', ratio: { width: MAX_SIDE + 1, height: 9 } } },
      { crop: { kind: 'ratio', ratio: { width: 16, height: MAX_SIDE + 1 } } },
      { crop: { kind: 'ratio', ratio: { width: 1.5, height: 9 } } },
      { resize: undefined },
      { resize: 'none' },
      { resize: { mode: 'zoom' } },
      { resize: { mode: 'zoom', width: null, height: null, lock: true } },
      { resize: { mode: 'percent', percent: 0 } },
      { resize: { mode: 'percent', percent: 1001 } },
      { resize: { mode: 'percent', percent: 50.5 } },
      { resize: { mode: 'percent' } },
      { resize: { mode: 'pixels', width: 0, height: null, lock: true } },
      { resize: { mode: 'pixels', width: MAX_SIDE + 1, height: null, lock: true } },
      { resize: { mode: 'pixels', width: null, height: 0, lock: true } },
      { resize: { mode: 'pixels', width: null, height: MAX_SIDE + 1, lock: true } },
      { resize: { mode: 'pixels', width: 1.5, height: null, lock: true } },
      { resize: { mode: 'pixels', width: null, height: null } },
      { resize: { mode: 'pixels', width: null, height: null, lock: 1 } },
      { resize: { mode: 'pixels', width: undefined, height: null, lock: true } },
      { format: 'gif' },
      { format: undefined },
      { quality: 0 },
      { quality: 101 },
      { quality: 50.5 },
      { quality: '90' },
      { quality: undefined },
    ];
    for (const changes of refused) {
      expect(isEditJob(edit(changes)), JSON.stringify(changes)).toBe(false);
    }
  });
});

describe('createEditTask', () => {
  const raster = flat(4, 2, [9, 8, 7, 255]);
  const decode = vi.fn((): Promise<Raster> => Promise.resolve(raster));
  const encode = vi.fn((): Promise<Blob> => Promise.resolve(new Blob(['saved'])));
  const task = createEditTask({ decode, encode });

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

  it('runs a preview job with the decoder', async () => {
    const result = await task(
      { kind: 'preview', file: new Blob([png(4, 2)]), maxSide: 2 },
      { progress: vi.fn() },
    );
    expect(result).toMatchObject({ kind: 'preview', ok: true, width: 4, height: 2 });
    expect(decode).toHaveBeenCalledTimes(1);
    expect(encode).not.toHaveBeenCalled();
  });

  it('runs an edit job with decoder and encoder and reports its progress', async () => {
    const progress = vi.fn();
    const result = await task(
      {
        kind: 'edit',
        file: new Blob([png(4, 2)]),
        settings: {
          ...settings,
          orientation: { turns: 0, mirrored: false },
          crop: { kind: 'none' },
          resize: { mode: 'none' },
        },
      },
      { progress },
    );
    expect(result).toMatchObject({ kind: 'edit', ok: true, format: 'webp', width: 4, height: 2 });
    expect(encode).toHaveBeenCalledTimes(1);
    expect(progress).toHaveBeenCalledTimes(3);
  });
});

describe('transferOf', () => {
  it('moves the pixels of a finished preview and nothing else', () => {
    const picture = flat(2, 2, [0, 0, 0, 255]);
    expect(transferOf({ kind: 'preview', ok: true, raster: picture, width: 2, height: 2 })).toEqual(
      [picture.data.buffer],
    );
    expect(transferOf({ kind: 'preview', ok: false, issue: 'failed' })).toEqual([]);
    expect(transferOf({ kind: 'inspect', ok: false, issue: 'failed' })).toEqual([]);
    expect(transferOf({ kind: 'inspect', ok: true, format: 'png', width: 1, height: 1 })).toEqual(
      [],
    );
    expect(transferOf({ kind: 'edit', ok: false, issue: 'failed' })).toEqual([]);
    expect(
      transferOf({
        kind: 'edit',
        ok: true,
        blob,
        format: 'png',
        width: 1,
        height: 1,
        crc32: 0,
      }),
    ).toEqual([]);
  });
});

describe('client', () => {
  type Kind = 'inspect' | 'preview' | 'edit';
  const answers: Record<Kind, EditResult> = {
    inspect: { kind: 'inspect', ok: true, format: 'png', width: 3, height: 2 },
    preview: { kind: 'preview', ok: true, raster: flat(1, 1, [0, 0, 0, 255]), width: 3, height: 2 },
    edit: { kind: 'edit', ok: false, issue: 'failed' },
  };

  /** The weight each call of the runner passed on. */
  function weights(run: ReturnType<typeof vi.fn>): (number | undefined)[] {
    return (run.mock.calls as [EditJob, { weight?: number } | undefined][]).map(
      ([, options]) => options?.weight,
    );
  }

  function runnerAnswering(kind: Kind): {
    runner: EditRunner;
    run: ReturnType<typeof vi.fn>;
  } {
    const run = vi.fn(
      (_job: EditJob, options?: Parameters<EditRunner['run']>[1]): Promise<EditResult> => {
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

    const preview = runnerAnswering('preview');
    expect(await previewImageFile(preview.runner, blob, 512)).toBe(answers.preview);
    expect(preview.run.mock.calls[0]?.[0]).toEqual({ kind: 'preview', file: blob, maxSide: 512 });

    const edit = runnerAnswering('edit');
    expect(await editImageFile(edit.runner, blob, settings)).toBe(answers.edit);
    expect(edit.run.mock.calls[0]?.[0]).toEqual({ kind: 'edit', file: blob, settings });
  });

  it('passes the abort signal on and reports progress as two numbers', async () => {
    const { runner, run } = runnerAnswering('edit');
    const progress = vi.fn();
    const { signal } = new AbortController();
    await editImageFile(runner, blob, settings, { signal, onProgress: progress });
    expect(run.mock.calls[0]?.[1]).toMatchObject({ signal });
    expect(progress).toHaveBeenCalledWith(2, 3);
    // No progress callback: nothing breaks.
    await editImageFile(runner, blob, settings);
  });

  it('weighs the jobs for the pool: nothing for a header, what the caller says for the others', async () => {
    const inspect = runnerAnswering('inspect');
    await inspectImageFile(inspect.runner, blob);
    await inspectImageFile(inspect.runner, blob, { weight: 99 });
    expect(weights(inspect.run)).toEqual([0, 0]);

    const preview = runnerAnswering('preview');
    await previewImageFile(preview.runner, blob, 512, { weight: 600 });
    expect(weights(preview.run)).toEqual([600]);

    const edit = runnerAnswering('edit');
    await editImageFile(edit.runner, blob, settings, { weight: 2400 });
    await editImageFile(edit.runner, blob, settings);
    expect(weights(edit.run)).toEqual([2400, undefined]);
  });

  it('refuses an answer of another kind than the job', async () => {
    await expect(inspectImageFile(runnerAnswering('edit').runner, blob)).rejects.toThrow(
      /inspect job/,
    );
    await expect(previewImageFile(runnerAnswering('inspect').runner, blob, 1)).rejects.toThrow(
      /preview job/,
    );
    await expect(editImageFile(runnerAnswering('preview').runner, blob, settings)).rejects.toThrow(
      /edit job/,
    );
  });

  it('lets a failure of the runner through', async () => {
    const runner: EditRunner = {
      run: () => Promise.reject(new Error('worker died')),
      terminate: vi.fn(),
    };
    await expect(inspectImageFile(runner, blob)).rejects.toThrow('worker died');
  });
});

describe('names', () => {
  it('names an edited file after the original and the format it was saved as', () => {
    expect(editedName('photo.png', 'jpeg')).toBe('photo_edited.jpg');
    expect(editedName('photo.JPEG', 'png')).toBe('photo_edited.png');
    expect(editedName('holiday.2024.webp', 'webp')).toBe('holiday.2024_edited.webp');
    expect(editedName('a.b.c.gif', 'png')).toBe('a.b.c_edited.png');
    expect(editedName('no-extension', 'webp')).toBe('no-extension_edited.webp');
    expect(editedName('scan.tiff', 'png')).toBe('scan_edited.png');
    expect(editedName('...', 'png')).toBe('document_edited.png');
    expect(editedName('a/b\\c:d.png', 'png')).toBe('a_b_c_d_edited.png');
    for (const format of ['png', 'jpeg', 'webp'] as const) {
      expect(editedName('x.bmp', format).endsWith(`.${FORMAT_INFO[format].extension}`)).toBe(true);
    }
    expect(ZIP_NAME).toBe('images_edited.zip');
  });

  it('numbers repeated names, case-insensitively, and leaves the others alone', () => {
    expect(uniqueNames([])).toEqual([]);
    expect(uniqueNames(['a.png', 'b.png'])).toEqual(['a.png', 'b.png']);
    expect(uniqueNames(['a.png', 'a.png', 'a.png'])).toEqual(['a.png', 'a-2.png', 'a-3.png']);
    expect(uniqueNames(['A.png', 'a.PNG'])).toEqual(['A.png', 'a-2.PNG']);
    expect(uniqueNames(['a', 'a'])).toEqual(['a', 'a-2']);
    // A numbered name that is taken moves on.
    expect(uniqueNames(['a-2.png', 'a.png', 'a.png'])).toEqual(['a-2.png', 'a.png', 'a-3.png']);
    expect(uniqueNames(['a.b.png', 'a.b.png'])).toEqual(['a.b.png', 'a.b-2.png']);
    // A name that starts with its only dot has no stem: the whole name is the extension.
    expect(uniqueNames(['.png', '.png'])).toEqual(['.png', '-2.png']);
  });
});

describe('limits of a job', () => {
  it('lets all files together reach the total and not pass it', () => {
    expect(fitsTotalBytes(0)).toBe(true);
    expect(fitsTotalBytes(MAX_TOTAL_BYTES)).toBe(true);
    expect(fitsTotalBytes(MAX_TOTAL_BYTES + 1)).toBe(false);
    expect(MAX_FILE_BYTES).toBeLessThanOrEqual(MAX_TOTAL_BYTES);
    expect(MAX_FILES).toBe(100);
    expect(POOL_SIZE).toBe(2);
  });
});

describe('paintRaster', () => {
  class FakeImageData {
    constructor(
      readonly data: Uint8ClampedArray,
      readonly width: number,
      readonly height: number,
    ) {}
  }

  it('gives the canvas the size of the picture and draws the pixels', () => {
    vi.stubGlobal('ImageData', FakeImageData);
    const put = vi.fn();
    const getContext = vi.fn(() => ({ putImageData: put }));
    const canvas = {
      width: 0,
      height: 0,
      getContext,
    } as unknown as HTMLCanvasElement;
    const picture = flat(3, 2, [1, 2, 3, 255]);
    paintRaster(canvas, picture);
    expect([canvas.width, canvas.height]).toEqual([3, 2]);
    expect(getContext).toHaveBeenCalledWith('2d');
    const [image, x, y] = item(put.mock.calls, 0) as [FakeImageData, number, number];
    expect(image).toBeInstanceOf(FakeImageData);
    expect([image.data, image.width, image.height, x, y]).toEqual([picture.data, 3, 2, 0, 0]);
  });

  it('leaves the canvas empty when the browser gives no drawing context', () => {
    const canvas = { width: 0, height: 0, getContext: () => null } as unknown as HTMLCanvasElement;
    expect(() => {
      paintRaster(canvas, flat(2, 2, [0, 0, 0, 255]));
    }).not.toThrow();
    expect([canvas.width, canvas.height]).toEqual([2, 2]);
  });
});

describe('worker.ts', () => {
  it('answers an inspect job, refuses a bad one, and moves the pixels of a preview', async () => {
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
      () => import('../../src/tools/image-edit/worker.ts'),
      [
        { type: 'run', id: 1, input: { kind: 'inspect', file } },
        { type: 'run', id: 2, input: { kind: 'inspect', file: 'nope' } },
        { type: 'run', id: 3, input: { kind: 'preview', file, maxSide: 4 } },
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
    expect(byId(2).message).toEqual({
      type: 'error',
      id: 2,
      message: 'the worker received input it cannot work with',
    });
    const preview = byId(3);
    expect(preview.message).toMatchObject({
      type: 'result',
      id: 3,
      output: { kind: 'preview', ok: true, width: 4, height: 2 },
    });
    expect(preview.transfer).toHaveLength(1);
  });
});

describe('createEditPool', () => {
  /** Workers that are started and never answer: what the pool does with the jobs is what the test looks at. */
  function silentWorkers(): number[] {
    const started: number[] = [];
    vi.stubGlobal(
      'Worker',
      class FakeWorker {
        readonly postMessage = vi.fn();
        readonly terminate = vi.fn();
        readonly addEventListener = vi.fn();
        constructor() {
          started.push(started.length);
        }
      },
    );
    return started;
  }

  it('takes as much as the largest picture holds, so the pictures of two jobs together may not be larger than one', () => {
    expect(POOL_CAPACITY).toBe(MAX_PIXELS);
    expect(createEditPool().capacity).toBe(MAX_PIXELS);
  });

  it('runs two edits of 50 MP one after the other, and two of 25 MP side by side', () => {
    const started = silentWorkers();
    const large = createEditPool();
    for (let job = 0; job < 2; job += 1) {
      void large
        .run({ kind: 'inspect', file: blob }, { weight: MAX_PIXELS })
        .catch(() => undefined);
    }
    expect(large.running).toBe(1);
    expect(large.queued).toBe(1);
    expect(started).toHaveLength(1);
    large.terminate();

    const half = createEditPool();
    for (let job = 0; job < 2; job += 1) {
      void half
        .run({ kind: 'inspect', file: blob }, { weight: MAX_PIXELS / 2 })
        .catch(() => undefined);
    }
    expect(half.running).toBe(2);
    expect(half.queued).toBe(0);
    // A header costs nothing: it is read next to a picture of 50 MP.
    const big = createEditPool();
    void big.run({ kind: 'inspect', file: blob }, { weight: MAX_PIXELS }).catch(() => undefined);
    void big.run({ kind: 'inspect', file: blob }, { weight: 0 }).catch(() => undefined);
    expect(big.running).toBe(2);
    half.terminate();
    big.terminate();
  });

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
    const pool = createEditPool();
    for (let job = 0; job < POOL_SIZE + 2; job += 1) {
      void pool.run({ kind: 'inspect', file: blob }).catch(() => undefined);
    }
    pool.terminate();
    expect(created).toHaveLength(POOL_SIZE);
    for (const worker of created) {
      expect(worker.url.pathname.endsWith('/image-edit/worker.ts')).toBe(true);
      expect(worker.options).toEqual({ type: 'module' });
    }
  });
});
