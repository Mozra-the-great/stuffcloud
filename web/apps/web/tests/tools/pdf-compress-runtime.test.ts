import type * as Tools from '@stuffcloud/tools';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  compressFile,
  surveyFile,
  type CompressRunner,
} from '../../src/tools/pdf-compress/client.ts';
import {
  DEFAULT_PRESET,
  isPresetId,
  PRESET_IDS,
  PRESETS,
  SHRINK_MARGIN,
} from '../../src/tools/pdf-compress/presets.ts';
import { psnr } from '../../src/tools/pdf-compress/quality.ts';
import { compressedName } from '../../src/tools/pdf-compress/names.ts';
import {
  createCompressTask,
  isCompressJob,
  transferOf,
} from '../../src/tools/pdf-compress/task.ts';
import type { CompressJob, CompressResult, Report } from '../../src/tools/pdf-compress/types.ts';
import { flat, noise, random, rasterOf } from '../raster-helpers.ts';
import { nodeCodec } from '../pdf-compress-codec.ts';
import { makePhotoPdf, makeTextPdf } from '../pdf-compress-fixtures.ts';

const blob = new Blob(['x']);

describe('the presets', () => {
  it('are low, medium and high, from the finest to the smallest', () => {
    expect(PRESET_IDS).toEqual(['low', 'medium', 'high']);
    expect(DEFAULT_PRESET).toBe('medium');
    expect(Object.keys(PRESETS)).toEqual(['low', 'medium', 'high']);
  });

  it('shrink to a lower resolution, with a lower quality and a lower floor, the stronger they are', () => {
    const [low, medium, high] = PRESET_IDS.map((id) => PRESETS[id]);
    expect([low?.dpi, medium?.dpi, high?.dpi]).toEqual([220, 150, 100]);
    expect([low?.quality, medium?.quality, high?.quality]).toEqual([85, 75, 60]);
    expect([low?.minPsnr, medium?.minPsnr, high?.minPsnr]).toEqual([34, 30, 26]);
    for (const id of PRESET_IDS) {
      expect(PRESETS[id].maxShare).toBe(0.9);
    }
    expect(SHRINK_MARGIN).toBe(1.15);
  });

  it('are told from every other value', () => {
    for (const id of PRESET_IDS) {
      expect(isPresetId(id)).toBe(true);
    }
    for (const other of [
      '',
      'Low',
      'medium ',
      'extreme',
      'toString',
      '__proto__',
      1,
      null,
      undefined,
      {},
    ]) {
      expect(isPresetId(other), JSON.stringify(other)).toBe(false);
    }
  });
});

describe('psnr', () => {
  it('is infinite for equal pictures and NaN for pictures of different sizes', () => {
    const picture = noise(random(1), 8, 8);
    expect(psnr(picture, picture)).toBe(Number.POSITIVE_INFINITY);
    expect(psnr(flat(8, 8, [1, 2, 3, 255]), flat(8, 9, [1, 2, 3, 255]))).toBeNaN();
    expect(psnr(flat(8, 8, [1, 2, 3, 255]), flat(9, 8, [1, 2, 3, 255]))).toBeNaN();
  });

  it('is 10 log10(255^2 / mean squared error) over red, green and blue', () => {
    // Every colour value differs by 16: MSE 256, so 10 log10(65025 / 256).
    const value = psnr(flat(4, 4, [100, 100, 100, 255]), flat(4, 4, [116, 84, 116, 255]));
    expect(value).toBeCloseTo(10 * Math.log10(65_025 / 256), 10);
    // One value of one pixel of four differs by 255: MSE 255^2 / 12.
    const single = rasterOf(2, 2, (x, y) =>
      x === 0 && y === 0 ? [255, 0, 0, 255] : [0, 0, 0, 255],
    );
    expect(psnr(single, flat(2, 2, [0, 0, 0, 255]))).toBeCloseTo(10 * Math.log10(12), 10);
  });

  it('weighs the three colours alike, and does not look at opacity', () => {
    const base = flat(2, 2, [10, 10, 10, 255]);
    const red = psnr(base, flat(2, 2, [30, 10, 10, 255]));
    expect(psnr(base, flat(2, 2, [10, 30, 10, 255]))).toBe(red);
    expect(psnr(base, flat(2, 2, [10, 10, 30, 255]))).toBe(red);
    expect(psnr(base, flat(2, 2, [10, 10, 10, 0]))).toBe(Number.POSITIVE_INFINITY);
  });

  it('is symmetric, and falls when the difference grows', () => {
    const next = random(9);
    for (let round = 0; round < 50; round += 1) {
      const first = noise(next, 5, 5);
      const second = noise(next, 5, 5);
      expect(psnr(first, second)).toBe(psnr(second, first));
      const near = rasterOf(5, 5, (x, y) => {
        const at = (y * 5 + x) * 4;
        return [
          Math.min(255, (first.data[at] ?? 0) + 1),
          first.data[at + 1] ?? 0,
          first.data[at + 2] ?? 0,
          255,
        ];
      });
      expect(psnr(first, near)).toBeGreaterThan(psnr(first, second));
    }
  });
});

describe('compressedName', () => {
  it('appends _compressed to the base name', () => {
    expect(compressedName('report.pdf')).toBe('report_compressed.pdf');
    expect(compressedName('Report.PDF')).toBe('Report_compressed.pdf');
    expect(compressedName('a/b:c.pdf')).toBe('a_b_c_compressed.pdf');
    expect(compressedName('.pdf')).toBe('document_compressed.pdf');
    expect(compressedName('scan')).toBe('scan_compressed.pdf');
  });
});

describe('isCompressJob', () => {
  it('takes an inspect job and a compress job with a preset', () => {
    expect(isCompressJob({ kind: 'inspect', file: blob })).toBe(true);
    for (const preset of PRESET_IDS) {
      expect(isCompressJob({ kind: 'compress', file: blob, preset })).toBe(true);
    }
  });

  it('refuses everything else', () => {
    const refused: unknown[] = [
      undefined,
      null,
      'job',
      7,
      {},
      { kind: 'inspect' },
      { kind: 'inspect', file: 'file' },
      { kind: 'compress', file: blob },
      { kind: 'compress', file: blob, preset: 'extreme' },
      { kind: 'compress', file: blob, preset: 3 },
      { kind: 'compress', preset: 'low' },
      { kind: 'compress', file: 'file', preset: 'low' },
      { kind: 'other', file: blob, preset: 'low' },
    ];
    for (const value of refused) {
      expect(isCompressJob(value), JSON.stringify(value)).toBe(false);
    }
  });
});

describe('createCompressTask', () => {
  it('inspects a file and reports the one step', async () => {
    const progress = vi.fn();
    const run = createCompressTask({ codec: nodeCodec });
    const file = new Blob([await makeTextPdf(2)]);
    const output = await run({ kind: 'inspect', file }, { progress });
    expect(output).toMatchObject({ kind: 'inspect', ok: true });
    expect(progress.mock.calls).toEqual([[1, 1]]);
  });

  it('compresses with the preset it was given and reports progress up to the total', async () => {
    const progress = vi.fn();
    const run = createCompressTask({ codec: nodeCodec });
    const file = new Blob([await makeTextPdf(2)]);
    const output = await run({ kind: 'compress', file, preset: 'high' }, { progress });
    expect(output).toMatchObject({ kind: 'compress', ok: true });
    expect(progress.mock.calls.at(-1)).toEqual([1, 1]);
  });
});

describe('transferOf', () => {
  it('moves the bytes of a finished file and nothing else', () => {
    const bytes = new Uint8Array(3);
    const report: Report = {
      pageCount: 1,
      pictures: 0,
      recompressed: 0,
      kept: 0,
      untouched: 0,
      picturesBefore: 0,
      picturesAfter: 0,
      worstPsnr: Number.POSITIVE_INFINITY,
      signed: false,
    };
    expect(transferOf({ kind: 'compress', ok: true, bytes, report })).toEqual([bytes.buffer]);
    expect(transferOf({ kind: 'compress', ok: false, issue: 'broken' })).toEqual([]);
    expect(transferOf({ kind: 'inspect', ok: false, issue: 'broken' })).toEqual([]);
    expect(
      transferOf({
        kind: 'inspect',
        ok: true,
        survey: { pageCount: 1, readable: 0, readableBytes: 0, pictures: 0, signed: false },
      }),
    ).toEqual([]);
  });
});

function scripted(output: CompressResult): {
  runner: CompressRunner;
  inputs: CompressJob[];
  signals: unknown[];
  progress: ((progress: { completed: number; total: number }) => void)[];
} {
  const inputs: CompressJob[] = [];
  const signals: unknown[] = [];
  const progress: ((progress: { completed: number; total: number }) => void)[] = [];
  return {
    inputs,
    signals,
    progress,
    runner: {
      run: (input, options) => {
        inputs.push(input);
        signals.push(options?.signal);
        if (options?.onProgress !== undefined) {
          progress.push(options.onProgress);
          options.onProgress({ completed: 2, total: 5 });
        }
        return Promise.resolve(output);
      },
      terminate: vi.fn(),
    },
  };
}

describe('the typed calls', () => {
  it('send the job and hand the signal on', async () => {
    const signal = new AbortController().signal;
    const survey = scripted({ kind: 'inspect', ok: false, issue: 'broken' });
    expect(await surveyFile(survey.runner, blob, { signal })).toEqual({
      kind: 'inspect',
      ok: false,
      issue: 'broken',
    });
    expect(survey.inputs).toEqual([{ kind: 'inspect', file: blob }]);
    expect(survey.signals).toEqual([signal]);
    const compress = scripted({ kind: 'compress', ok: false, issue: 'broken' });
    await compressFile(compress.runner, blob, 'high', { signal });
    expect(compress.inputs).toEqual([{ kind: 'compress', file: blob, preset: 'high' }]);
    expect(compress.signals).toEqual([signal]);
  });

  it('turn the progress of the pool into two numbers, and work without options', async () => {
    const onProgress = vi.fn();
    const compress = scripted({ kind: 'compress', ok: false, issue: 'broken' });
    await compressFile(compress.runner, blob, 'low', { onProgress });
    expect(onProgress.mock.calls).toEqual([[2, 5]]);
    const plain = scripted({ kind: 'compress', ok: false, issue: 'broken' });
    await compressFile(plain.runner, blob, 'low');
    await surveyFile(scripted({ kind: 'inspect', ok: false, issue: 'broken' }).runner, blob);
    expect(plain.signals).toEqual([undefined]);
  });

  it('refuse an answer of the wrong kind', async () => {
    await expect(
      surveyFile(scripted({ kind: 'compress', ok: false, issue: 'broken' }).runner, blob),
    ).rejects.toThrow('inspect job with something else');
    await expect(
      compressFile(scripted({ kind: 'inspect', ok: false, issue: 'broken' }).runner, blob, 'low'),
    ).rejects.toThrow('compress job with something else');
  });
});

describe('the worker, its pool and the browser codec', () => {
  const served: {
    handler: (input: unknown, context: unknown) => unknown;
    options: Record<string, unknown>;
  }[] = [];

  beforeEach(() => {
    served.length = 0;
    vi.resetModules();
    vi.doMock('@stuffcloud/tools', async (original) => ({
      ...(await original<typeof Tools>()),
      serveWorker: (
        handler: (input: unknown, context: unknown) => unknown,
        serveOptions: Record<string, unknown>,
      ) => {
        served.push({ handler, options: serveOptions });
      },
    }));
  });

  afterEach(() => {
    vi.doUnmock('@stuffcloud/tools');
    vi.doUnmock('../../src/images/codec.ts');
    vi.doUnmock('../../src/images/strip.ts');
    vi.unstubAllGlobals();
  });

  it('serves jobs from worker.ts with the guard and the transfer list', async () => {
    await import('../../src/tools/pdf-compress/worker.ts');
    expect(served).toHaveLength(1);
    const accepts = served[0]?.options['accepts'] as (value: unknown) => boolean;
    expect(accepts({ kind: 'inspect', file: blob })).toBe(true);
    expect(accepts({ kind: 'compress', file: blob, preset: 'nope' })).toBe(false);
    const transfer = served[0]?.options['transfer'] as (output: unknown) => object[];
    const bytes = new Uint8Array(2);
    expect(transfer({ kind: 'compress', ok: true, bytes })).toEqual([bytes.buffer]);
    const output = await served[0]?.handler(
      { kind: 'inspect', file: new Blob([await makeTextPdf(1)]) },
      { progress: vi.fn() },
    );
    expect(output).toMatchObject({ kind: 'inspect', ok: true });
  });

  it('gives the task the browser codec of codec.ts', async () => {
    const decodeJpeg = vi.fn(nodeCodec.decodeJpeg);
    vi.doMock('../../src/tools/pdf-compress/codec.ts', () => ({
      browserCodec: { ...nodeCodec, decodeJpeg },
    }));
    await import('../../src/tools/pdf-compress/worker.ts');
    const output = await served[0]?.handler(
      { kind: 'compress', file: new Blob([await makePhotoPdf(1)]), preset: 'medium' },
      { progress: vi.fn() },
    );
    expect(output).toMatchObject({ kind: 'compress', ok: true, report: { recompressed: 1 } });
    expect(decodeJpeg).toHaveBeenCalled();
    vi.doUnmock('../../src/tools/pdf-compress/codec.ts');
  });

  it('starts one worker from worker.ts as a module', async () => {
    const created: { url: URL; options: WorkerOptions | undefined }[] = [];
    vi.stubGlobal(
      'Worker',
      class FakeWorker {
        readonly postMessage = vi.fn();
        readonly terminate = vi.fn();
        readonly addEventListener = vi.fn();
        constructor(url: URL, workerOptions?: WorkerOptions) {
          created.push({ url, options: workerOptions });
        }
      },
    );
    const { createCompressPool, POOL_SIZE } = await import('../../src/tools/pdf-compress/pool.ts');
    const pool = createCompressPool();
    for (let job = 0; job < 3; job += 1) {
      void pool.run({ kind: 'inspect', file: blob }).catch(() => undefined);
    }
    pool.terminate();
    expect(POOL_SIZE).toBe(1);
    expect(created).toHaveLength(1);
    expect(created[0]?.url.pathname.endsWith('/pdf-compress/worker.ts')).toBe(true);
    expect(created[0]?.options).toEqual({ type: 'module' });
  });

  it('reads a JPEG as it is stored and saves one without its metadata', async () => {
    const decoded = flat(2, 2, [1, 2, 3, 255]);
    const decodeRaster = vi.fn(() => Promise.resolve(decoded));
    const encodeRaster = vi.fn(() => Promise.resolve(new Blob([new Uint8Array([1, 2, 3])])));
    const stripped = new Uint8Array([9]);
    const stripMetadata = vi.fn(() => stripped);
    vi.doMock('../../src/images/codec.ts', () => ({ decodeRaster, encodeRaster }));
    vi.doMock('../../src/images/strip.ts', () => ({ stripMetadata }));
    const { browserCodec } = await import('../../src/tools/pdf-compress/codec.ts');
    // A profile inside the file does not count: the browser never sees it.
    expect(await browserCodec.decodeJpeg(new Uint8Array([7, 8]))).toBe(decoded);
    expect(stripMetadata).toHaveBeenLastCalledWith(new Uint8Array([7, 8]), 'jpeg');
    const [file, orientation] = decodeRaster.mock.calls[0] as unknown as [Blob, string];
    expect([file.type, file.size, orientation]).toEqual(['image/jpeg', 1, 'none']);
    const raster = flat(1, 1, [0, 0, 0, 255]);
    expect(await browserCodec.encodeJpeg(raster, 61)).toBe(stripped);
    expect(encodeRaster).toHaveBeenCalledWith(raster, 'jpeg', 61);
    expect(stripMetadata).toHaveBeenCalledWith(new Uint8Array([1, 2, 3]), 'jpeg');
  });
});
