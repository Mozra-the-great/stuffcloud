import type * as Tools from '@stuffcloud/tools';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { i18n } from '../../src/i18n/index.ts';
import {
  buildImagesPdf,
  inspectImageFile,
  type ImagesRunner,
} from '../../src/tools/images-to-pdf/client.ts';
import { imageIssueText } from '../../src/tools/images-to-pdf/issues.ts';
import { pdfName } from '../../src/tools/images-to-pdf/names.ts';
import { createImagesTask, isImagesInput, transferOf } from '../../src/tools/images-to-pdf/task.ts';
import type { ImageIssue, ImagesInput, ImagesOutput } from '../../src/tools/images-to-pdf/types.ts';
import { jpeg, png } from '../image-fixtures.ts';

const blob = new Blob(['x']);
const OPTIONS = { size: 'a4', orientation: 'auto', marginMm: 10, fitDpi: 150 } as const;

beforeEach(() => {
  i18n.setLocale('en');
});

describe('isImagesInput', () => {
  const build = { kind: 'build', files: [blob], options: OPTIONS };

  it('takes an inspect job with a file and a build job with files and sane options', () => {
    expect(isImagesInput({ kind: 'inspect', file: blob })).toBe(true);
    expect(isImagesInput(build)).toBe(true);
    expect(isImagesInput({ ...build, files: [] })).toBe(true);
  });

  it('refuses everything else', () => {
    for (const value of [
      undefined,
      null,
      'build',
      42,
      {},
      { kind: 'inspect' },
      { kind: 'nope', files: [blob], options: OPTIONS },
      { kind: 'inspect', file: 'file' },
      { kind: 'nope', file: blob },
      { ...build, files: 'x' },
      { ...build, files: [blob, 'x'] },
      { kind: 'build', options: OPTIONS },
      { ...build, options: undefined },
      { ...build, options: null },
      { ...build, options: 'a4' },
    ]) {
      expect(isImagesInput(value), JSON.stringify(value)).toBe(false);
    }
  });

  it('checks every option against what the tool offers', () => {
    const with_ = (over: Record<string, unknown>): unknown => ({
      ...build,
      options: { ...OPTIONS, ...over },
    });
    for (const size of ['fit', 'a4', 'letter']) {
      expect(isImagesInput(with_({ size }))).toBe(true);
    }
    for (const orientation of ['auto', 'portrait', 'landscape']) {
      expect(isImagesInput(with_({ orientation }))).toBe(true);
    }
    for (const fitDpi of [72, 96, 150, 300]) {
      expect(isImagesInput(with_({ fitDpi }))).toBe(true);
    }
    for (const marginMm of [0, 1, 25.5, 50]) {
      expect(isImagesInput(with_({ marginMm })), String(marginMm)).toBe(true);
    }
    expect(isImagesInput(with_({ size: 'a3' }))).toBe(false);
    expect(isImagesInput(with_({ size: undefined }))).toBe(false);
    expect(isImagesInput(with_({ orientation: 'diagonal' }))).toBe(false);
    expect(isImagesInput(with_({ fitDpi: 100 }))).toBe(false);
    expect(isImagesInput(with_({ fitDpi: '150' }))).toBe(false);
    expect(isImagesInput(with_({ marginMm: -1 }))).toBe(false);
    expect(isImagesInput(with_({ marginMm: 50.1 }))).toBe(false);
    expect(isImagesInput(with_({ marginMm: Number.NaN }))).toBe(false);
    expect(isImagesInput(with_({ marginMm: '10' }))).toBe(false);
  });
});

describe('the task', () => {
  it('inspects a file and reports one step', async () => {
    const task = createImagesTask({ decode: vi.fn() });
    const progress = vi.fn();
    const output = await task({ kind: 'inspect', file: new Blob([png(8, 9)]) }, { progress });
    expect(output).toEqual({ kind: 'inspect', ok: true, format: 'png', width: 8, height: 9 });
    expect(progress).toHaveBeenCalledExactlyOnceWith(1, 1);
  });

  it('builds with the decoder it was given and passes progress on', async () => {
    const decode = vi.fn(() =>
      Promise.resolve({ width: 4, height: 4, rgb: new Uint8Array(48), alpha: undefined }),
    );
    const progress = vi.fn();
    const output = await createImagesTask({ decode })(
      {
        kind: 'build',
        files: [new Blob([png(4, 4)]), new Blob([jpeg({ width: 5, height: 5 })])],
        options: OPTIONS,
      },
      { progress },
    );
    expect(output).toMatchObject({ kind: 'build', ok: true, pageCount: 2 });
    expect(decode).toHaveBeenCalledTimes(1);
    expect(progress.mock.calls).toEqual([
      [1, 3],
      [2, 3],
      [3, 3],
    ]);
  });

  it('moves the finished PDF to the page and nothing else', () => {
    const bytes = new Uint8Array(4);
    expect(transferOf({ kind: 'build', ok: true, bytes, pageCount: 1 })).toEqual([bytes.buffer]);
    expect(transferOf({ kind: 'build', ok: false, issue: 'failed' })).toEqual([]);
    expect(transferOf({ kind: 'inspect', ok: false, issue: 'unsupported' })).toEqual([]);
    expect(transferOf({ kind: 'inspect', ok: true, format: 'png', width: 1, height: 1 })).toEqual(
      [],
    );
  });
});

describe('the calls of the page', () => {
  function runner(answer: ImagesOutput): ImagesRunner & { run: ReturnType<typeof vi.fn> } {
    return {
      run: vi.fn(
        (
          _input: ImagesInput,
          options?: {
            onProgress?: ((p: { completed: number; total: number }) => void) | undefined;
          },
        ) => {
          options?.onProgress?.({ completed: 1, total: 2 });
          return Promise.resolve(answer);
        },
      ),
      terminate: vi.fn(),
    };
  }

  it('asks to inspect and returns the answer', async () => {
    const answer: ImagesOutput = { kind: 'inspect', ok: true, format: 'gif', width: 2, height: 3 };
    const fake = runner(answer);
    const signal = new AbortController().signal;
    const onProgress = vi.fn();
    expect(await inspectImageFile(fake, blob, { signal, onProgress })).toBe(answer);
    expect(fake.run.mock.calls[0]?.[0]).toEqual({ kind: 'inspect', file: blob });
    expect(fake.run.mock.calls[0]?.[1]).toMatchObject({ signal });
    expect(onProgress).toHaveBeenCalledWith(1, 2);
    await inspectImageFile(fake, blob);
  });

  it('asks to build with the options', async () => {
    const answer: ImagesOutput = { kind: 'build', ok: false, issue: 'failed' };
    const fake = runner(answer);
    expect(await buildImagesPdf(fake, [blob, blob], OPTIONS)).toBe(answer);
    expect(fake.run.mock.calls[0]?.[0]).toEqual({
      kind: 'build',
      files: [blob, blob],
      options: OPTIONS,
    });
  });

  it('refuses an answer of the other kind', async () => {
    await expect(
      inspectImageFile(runner({ kind: 'build', ok: false, issue: 'failed' }), blob),
    ).rejects.toThrow(new TypeError('the worker answered an inspect job with something else'));
    await expect(
      buildImagesPdf(runner({ kind: 'inspect', ok: false, issue: 'failed' }), [blob], OPTIONS),
    ).rejects.toThrow(new TypeError('the worker answered a build job with something else'));
  });
});

describe('the names and the sentences', () => {
  it('names the PDF after a single image and `images.pdf` otherwise', () => {
    expect(pdfName(['holiday.jpg'])).toBe('holiday.pdf');
    expect(pdfName(['Scan 1.2.PNG'])).toBe('Scan 1.2.pdf');
    expect(pdfName(['photo.jpeg'])).toBe('photo.pdf');
    expect(pdfName(['a/b\\c:d.webp'])).toBe('a_b_c_d.pdf');
    expect(pdfName(['noextension'])).toBe('noextension.pdf');
    expect(pdfName(['.jpg'])).toBe('document.pdf');
    expect(pdfName(['a.jpg', 'b.jpg'])).toBe('images.pdf');
    expect(pdfName([])).toBe('images.pdf');
  });

  it('tells the visitor why an image cannot be used, in both languages', () => {
    const issues: ImageIssue[] = [
      'unsupported',
      'too-many-pixels',
      'too-large',
      'out-of-memory',
      'failed',
    ];
    const en = issues.map((issue) => imageIssueText(issue, 'cat.png'));
    expect(en[0]).toBe(
      'cat.png is not an image this tool can read (JPEG, PNG, WebP, GIF or BMP) or it is damaged.',
    );
    expect(en[1]).toBe('cat.png has too many pixels: at most 36 megapixels, or 100 for a JPEG.');
    expect(en[2]).toBe('The images are too large together: the limit is 256MB for one PDF.');
    expect(en[3]).toContain('ran out of memory while working on cat.png');
    expect(en[4]).toContain('could not read cat.png');
    i18n.setLocale('de');
    expect(imageIssueText('too-many-pixels', 'cat.png')).toBe(
      'cat.png hat zu viele Pixel: höchstens 36 Megapixel, bei einem JPEG 100.',
    );
  });
});

describe('the worker and its pool', () => {
  const served: {
    handler: (input: unknown, context: unknown) => unknown;
    options: Record<string, unknown>;
  }[] = [];

  beforeEach(() => {
    vi.resetModules();
    served.length = 0;
    vi.doMock('@stuffcloud/tools', async (original) => ({
      ...(await original<typeof Tools>()),
      serveWorker: (
        handler: (input: unknown, context: unknown) => unknown,
        options: Record<string, unknown>,
      ): void => {
        served.push({ handler, options });
      },
    }));
  });

  afterEach(() => {
    vi.doUnmock('@stuffcloud/tools');
    vi.unstubAllGlobals();
  });

  it('serves jobs from images-worker with the guard, the transfer list and the browser decoder', async () => {
    const decode = vi.fn();
    vi.doMock('../../src/tools/images-to-pdf/decode.ts', () => ({ decodeInBrowser: decode }));
    await import('../../src/tools/images-to-pdf/images-worker.ts');
    expect(served).toHaveLength(1);
    const { handler, options } = served[0] ?? { handler: () => undefined, options: {} };
    expect(
      (options['accepts'] as (value: unknown) => boolean)({ kind: 'inspect', file: blob }),
    ).toBe(true);
    expect((options['accepts'] as (value: unknown) => boolean)({ kind: 'nope' })).toBe(false);
    const output = await handler(
      { kind: 'inspect', file: new Blob([png(3, 3)]) },
      { progress: vi.fn() },
    );
    expect(output).toMatchObject({ ok: true, width: 3 });
    expect((options['transfer'] as (output: unknown) => object[])(output)).toEqual([]);
    await handler(
      { kind: 'build', files: [new Blob([png(5, 5)])], options: OPTIONS },
      { progress: vi.fn() },
    );
    expect(decode).toHaveBeenCalledTimes(1);
    vi.doUnmock('../../src/tools/images-to-pdf/decode.ts');
  });

  it('starts two workers from images-worker.ts as modules', async () => {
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
    const { createImagesPool, POOL_SIZE } = await import('../../src/tools/images-to-pdf/pool.ts');
    const pool = createImagesPool();
    for (let job = 0; job < 3; job += 1) {
      void pool.run({ kind: 'inspect', file: blob }).catch(() => undefined);
    }
    pool.terminate();
    expect(POOL_SIZE).toBe(2);
    expect(created).toHaveLength(2);
    expect(
      created.every((entry) => entry.url.pathname.endsWith('/images-to-pdf/images-worker.ts')),
    ).toBe(true);
    expect(created.every((entry) => entry.options?.type === 'module')).toBe(true);
  });
});
