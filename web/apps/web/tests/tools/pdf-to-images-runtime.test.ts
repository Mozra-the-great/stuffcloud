import type * as Tools from '@stuffcloud/tools';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { i18n } from '../../src/i18n/index.ts';
import { MAX_OUTPUT_BYTES, MAX_RENDER_PAGES } from '../../src/tools/pdf-to-images/limits.ts';
import { renderInWorker, type RenderRunner } from '../../src/tools/pdf-to-images/client.ts';
import { DEFAULT_QUALITY, FORMAT_INFO, OUTPUT_FORMATS } from '../../src/images/formats.ts';
import { renderFailureText } from '../../src/tools/pdf-to-images/issues.ts';
import { imageName, planPages } from '../../src/tools/pdf-to-images/plan.ts';
import { createRenderTask, isRenderInput } from '../../src/tools/pdf-to-images/task.ts';
import type { RenderInput, RenderOutput } from '../../src/tools/pdf-to-images/types.ts';

const blob = new Blob(['x']);
const good = { file: blob, pages: [0, 2, 5], dpi: 150, format: 'png', quality: 90 };

beforeEach(() => {
  i18n.setLocale('en');
});

describe('formats', () => {
  it('knows the three formats, their types, extensions and which have a quality', () => {
    expect(OUTPUT_FORMATS).toEqual(['png', 'jpeg', 'webp']);
    expect(FORMAT_INFO).toEqual({
      png: { mime: 'image/png', extension: 'png', lossy: false, alpha: true },
      jpeg: { mime: 'image/jpeg', extension: 'jpg', lossy: true, alpha: false },
      webp: { mime: 'image/webp', extension: 'webp', lossy: true, alpha: true },
    });
    expect(DEFAULT_QUALITY).toBe(90);
  });
});

describe('isRenderInput', () => {
  it('takes a job with a file, ascending pages, a resolution, a format and a quality', () => {
    expect(isRenderInput(good)).toBe(true);
    for (const format of OUTPUT_FORMATS) {
      expect(isRenderInput({ ...good, format })).toBe(true);
    }
    for (const dpi of [72, 96, 150, 200, 300, 600]) {
      expect(isRenderInput({ ...good, dpi })).toBe(true);
    }
    for (const quality of [1, 50, 100]) {
      expect(isRenderInput({ ...good, quality })).toBe(true);
    }
    expect(isRenderInput({ ...good, pages: [0] })).toBe(true);
  });

  it('refuses everything else', () => {
    const refused: unknown[] = [
      undefined,
      null,
      'job',
      42,
      {},
      { ...good, file: 'file' },
      { ...good, file: undefined },
      { ...good, pages: [] },
      { ...good, pages: 'x' },
      { ...good, pages: [-1] },
      { ...good, pages: [1.5] },
      { ...good, pages: [Number.NaN] },
      { ...good, pages: ['1'] },
      { ...good, pages: [2, 1] },
      { ...good, pages: [1, 1] },
      { ...good, pages: [Number.MAX_SAFE_INTEGER + 1] },
      { ...good, dpi: 100 },
      { ...good, dpi: '150' },
      { ...good, format: 'gif' },
      { ...good, format: undefined },
      { ...good, quality: 0 },
      { ...good, quality: 101 },
      { ...good, quality: 50.5 },
      { ...good, quality: '90' },
      { ...good, quality: undefined },
    ];
    for (const value of refused) {
      expect(isRenderInput(value), JSON.stringify(value)).toBe(false);
    }
  });

  it('takes at most as many pages as a job may have', () => {
    const pages = (count: number): number[] => Array.from({ length: count }, (_, n) => n);
    expect(isRenderInput({ ...good, pages: pages(MAX_RENDER_PAGES) })).toBe(true);
    expect(isRenderInput({ ...good, pages: pages(MAX_RENDER_PAGES + 1) })).toBe(false);
    expect(isRenderInput({ ...good, pages: [0, Number.MAX_SAFE_INTEGER] })).toBe(true);
  });
});

describe('the task', () => {
  it('hands the job, the deps and the progress callback to the engine', async () => {
    vi.resetModules();
    const render = vi.fn(() => Promise.resolve({ ok: false, issue: 'broken' } as const));
    vi.doMock('../../src/tools/pdf-to-images/render.ts', () => ({ renderPages: render }));
    const { createRenderTask: create } = await import('../../src/tools/pdf-to-images/task.ts');
    const deps = { createCanvas: vi.fn() };
    const context = { progress: vi.fn() };
    const input = good as unknown as RenderInput;
    expect(await create(deps)(input, context)).toEqual({ ok: false, issue: 'broken' });
    expect(render).toHaveBeenCalledExactlyOnceWith(input, deps, context);
    vi.doUnmock('../../src/tools/pdf-to-images/render.ts');
    expect(typeof createRenderTask).toBe('function');
  });
});

describe('the call of the page', () => {
  it('passes the job, the signal and the progress on', async () => {
    const answer: RenderOutput = { ok: true, images: [] };
    const run = vi.fn(
      (
        _input: RenderInput,
        options?: {
          onProgress?: ((p: { completed: number; total: number }) => void) | undefined;
        },
      ) => {
        options?.onProgress?.({ completed: 2, total: 5 });
        return Promise.resolve(answer);
      },
    );
    const runner: RenderRunner = { run, terminate: vi.fn() };
    const signal = new AbortController().signal;
    const onProgress = vi.fn();
    const input = good as unknown as RenderInput;
    expect(await renderInWorker(runner, input, { signal, onProgress })).toBe(answer);
    expect(run.mock.calls[0]?.[0]).toBe(input);
    expect(run.mock.calls[0]?.[1]).toMatchObject({ signal });
    expect(onProgress).toHaveBeenCalledWith(2, 5);
    await renderInWorker(runner, input);
  });
});

describe('planPages', () => {
  it('takes every page of the document', () => {
    expect(planPages('all', '', 3)).toEqual({ ok: true, pages: [0, 1, 2] });
    expect(planPages('all', 'ignored', 1)).toEqual({ ok: true, pages: [0] });
    expect(planPages('all', '', MAX_RENDER_PAGES)).toMatchObject({ ok: true });
  });

  it('refuses a document with more pages than one job takes', () => {
    expect(planPages('all', '', MAX_RENDER_PAGES + 1)).toEqual({
      ok: false,
      message:
        'That is 1,001 pages; at most 1,000 can be converted at once. Choose “Page range” to convert a part.',
    });
  });

  it('reads ranges into ascending, unique, zero-based pages', () => {
    expect(planPages('range', '1-3, 5', 10)).toEqual({ ok: true, pages: [0, 1, 2, 4] });
    expect(planPages('range', '5, 1-3, 2-4', 10)).toEqual({ ok: true, pages: [0, 1, 2, 3, 4] });
    expect(planPages('range', '8-', 10)).toEqual({ ok: true, pages: [7, 8, 9] });
    expect(planPages('range', '10', 10)).toEqual({ ok: true, pages: [9] });
  });

  it('says nothing while no range is typed, and what is wrong afterwards', () => {
    expect(planPages('range', '', 10)).toEqual({ ok: false, message: '' });
    expect(planPages('range', '   ', 10)).toEqual({ ok: false, message: '' });
    expect(planPages('range', '11', 10)).toEqual({
      ok: false,
      message: 'Page 11 does not exist: this PDF has 10 pages.',
    });
    expect(planPages('range', 'x', 10)).toEqual({
      ok: false,
      message: '“x” is not a page or a range.',
    });
    expect(planPages('range', '3-1', 10).ok).toBe(false);
  });

  it('refuses a range with more pages than one job takes, once duplicates are counted out', () => {
    const total = MAX_RENDER_PAGES * 2;
    expect(planPages('range', `1-${String(MAX_RENDER_PAGES)}`, total)).toMatchObject({ ok: true });
    expect(planPages('range', `1-${String(MAX_RENDER_PAGES)}, 1-5`, total)).toMatchObject({
      ok: true,
    });
    expect(planPages('range', `1-${String(MAX_RENDER_PAGES + 1)}`, total)).toEqual({
      ok: false,
      message:
        'That is 1,001 pages; at most 1,000 can be converted at once. Choose “Page range” to convert a part.',
    });
  });
});

describe('imageName', () => {
  it('numbers pages from 1, padded to the width of the page count so the names sort', () => {
    expect(imageName('report.pdf', 0, 5, 'png')).toBe('report_page-1.png');
    expect(imageName('report.pdf', 0, 12, 'png')).toBe('report_page-01.png');
    expect(imageName('report.pdf', 11, 12, 'png')).toBe('report_page-12.png');
    expect(imageName('report.pdf', 8, 1000, 'jpeg')).toBe('report_page-0009.jpg');
    expect(imageName('report.PDF', 0, 9, 'webp')).toBe('report_page-1.webp');
  });

  it('makes a safe name out of an odd one', () => {
    expect(imageName('a/b:c.pdf', 0, 3, 'png')).toBe('a_b_c_page-1.png');
    expect(imageName('.pdf', 0, 3, 'png')).toBe('document_page-1.png');
  });
});

describe('renderFailureText', () => {
  const context = { name: 'book.pdf', dpi: 600, format: 'webp' } as const;

  it('says which page is too large at the resolution and how far it can go', () => {
    expect(
      renderFailureText({ ok: false, issue: 'page-too-large', page: 2, maxDpi: 254 }, context),
    ).toBe(
      'Page 3 would be too large at 600 dpi. At most 254 dpi works for it: choose a lower resolution or leave the page out.',
    );
  });

  it('says which format the browser cannot save', () => {
    expect(renderFailureText({ ok: false, issue: 'format-unsupported' }, context)).toBe(
      'This browser cannot save WEBP images. Choose PNG or JPG.',
    );
    expect(
      renderFailureText({ ok: false, issue: 'format-unsupported' }, { ...context, format: 'jpeg' }),
    ).toContain('save JPG images');
  });

  it('says how large the pictures may be together', () => {
    expect(renderFailureText({ ok: false, issue: 'output-too-large' }, context)).toBe(
      'The images would be larger than 1GB together. Choose fewer pages or a lower resolution.',
    );
    expect(MAX_OUTPUT_BYTES).toBe(1024 ** 3);
  });

  it('names the page of a drawing failure and the file of a broken one', () => {
    expect(renderFailureText({ ok: false, issue: 'broken', page: 6 }, context)).toBe(
      'Page 7 of book.pdf could not be drawn.',
    );
    expect(renderFailureText({ ok: false, issue: 'broken' }, context)).toBe(
      'book.pdf could not be read: it is damaged or not a PDF.',
    );
  });

  it('uses the sentences of the other PDF tools for the rest', () => {
    expect(renderFailureText({ ok: false, issue: 'encrypted' }, context)).toContain(
      'protected with a password',
    );
    expect(renderFailureText({ ok: false, issue: 'out-of-memory', page: 1 }, context)).toContain(
      'ran out of memory',
    );
    expect(renderFailureText({ ok: false, issue: 'too-large' }, context)).toContain('too large');
    expect(renderFailureText({ ok: false, issue: 'empty' }, context)).toBe(
      'book.pdf has no pages.',
    );
  });

  it('speaks German', () => {
    i18n.setLocale('de');
    expect(renderFailureText({ ok: false, issue: 'broken', page: 0 }, context)).toBe(
      'Seite 1 von book.pdf konnte nicht gezeichnet werden.',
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

  it('serves jobs from render-worker on an OffscreenCanvas and a parser worker of its own', async () => {
    const canvases: [number, number][] = [];
    const FakeOffscreen = vi.fn(function (this: unknown, width: number, height: number): void {
      canvases.push([width, height]);
    });
    const workers: { url: URL; options: WorkerOptions | undefined }[] = [];
    const FakeWorker = vi.fn(function (this: unknown, url: URL, options?: WorkerOptions): void {
      workers.push({ url, options });
    });
    vi.stubGlobal('OffscreenCanvas', FakeOffscreen);
    vi.stubGlobal('Worker', FakeWorker);
    const render = vi.fn(() => Promise.resolve({ ok: true, images: [] }));
    vi.doMock('../../src/tools/pdf-to-images/render.ts', () => ({ renderPages: render }));
    await import('../../src/tools/pdf-to-images/render-worker.ts');
    expect(served).toHaveLength(1);
    const { handler, options } = served[0] ?? { handler: () => undefined, options: {} };
    expect((options['accepts'] as (value: unknown) => boolean)(good)).toBe(true);
    expect((options['accepts'] as (value: unknown) => boolean)({ file: blob })).toBe(false);
    expect(options['transfer']).toBeUndefined();
    await handler(good, { progress: vi.fn() });
    const deps = (
      render.mock.calls[0] as unknown as [
        unknown,
        { createCanvas: (w: number, h: number) => unknown; createParserWorker: () => unknown },
      ]
    )[1];
    deps.createCanvas(10, 20);
    expect(canvases).toEqual([[10, 20]]);
    deps.createParserWorker();
    expect(workers[0]?.url.pathname).toMatch(/pdf\.worker\.min\.mjs$/);
    expect(workers[0]?.options).toEqual({ type: 'module' });
    vi.doUnmock('../../src/tools/pdf-to-images/render.ts');
  });

  it('starts one worker from render-worker.ts as a module', async () => {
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
    const { createRenderPool, POOL_SIZE } = await import('../../src/tools/pdf-to-images/pool.ts');
    const pool = createRenderPool();
    for (let job = 0; job < 3; job += 1) {
      void pool.run(good as unknown as RenderInput).catch(() => undefined);
    }
    pool.terminate();
    expect(POOL_SIZE).toBe(1);
    expect(created).toHaveLength(1);
    expect(created[0]?.url.pathname.endsWith('/pdf-to-images/render-worker.ts')).toBe(true);
    expect(created[0]?.options).toEqual({ type: 'module' });
  });
});
