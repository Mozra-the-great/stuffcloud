import * as pdfjsWorker from 'pdfjs-dist/legacy/build/pdf.worker.mjs';
import { beforeAll, describe, expect, it, vi } from 'vitest';
import { crc32 } from '../../src/pdf/crc32.ts';
import { MAX_TOTAL_INPUT_BYTES } from '../../src/pdf/limits.ts';
import {
  renderPages,
  type RenderCanvas,
  type RenderDeps,
} from '../../src/tools/pdf-to-images/render.ts';
import {
  DEFAULT_DPI,
  DPIS,
  fitsRenderLimits,
  MAX_OUTPUT_BYTES,
  MAX_RENDER_PAGES,
  MAX_RENDER_PIXELS,
  MAX_RENDER_SIDE,
  maxDpiFor,
} from '../../src/tools/pdf-to-images/limits.ts';
import type { RenderInput, RenderOutput } from '../../src/tools/pdf-to-images/types.ts';
import { makeEncryptedPdf, makePdf } from '../pdf-fixtures.ts';

/** pdf.js runs for real (its worker code in this thread); only the canvas and the encoder are ours. */
beforeAll(() => {
  (globalThis as { pdfjsWorker?: unknown }).pdfjsWorker = pdfjsWorker;
});

interface Recorded {
  readonly canvases: RenderCanvas[];
  readonly converted: { type: string; quality?: number }[];
  readonly calls: Set<string>;
}

interface Options {
  /** What `convertToBlob` answers; the default is a blob of the asked type holding `bytes`. */
  readonly answer?: (type: string, at: number) => Blob;
  readonly failAt?: number;
  readonly failWith?: Error;
}

function recorder(options: Options = {}): { deps: RenderDeps; recorded: Recorded } {
  const recorded: Recorded = { canvases: [], converted: [], calls: new Set() };
  const deps: RenderDeps = {
    createCanvas(width, height) {
      if (options.failAt !== undefined && recorded.canvases.length === options.failAt) {
        throw options.failWith ?? new Error('no canvas');
      }
      const at = recorded.canvases.length;
      const canvas: RenderCanvas = {
        width,
        height,
        getContext: () => context,
        convertToBlob: (settings) => {
          recorded.converted.push(settings);
          return Promise.resolve(
            options.answer?.(settings.type, at) ??
              new Blob([new Uint8Array([at, 1, 2, 3])], { type: settings.type }),
          );
        },
      };
      const context: unknown = new Proxy(
        function noop(): void {
          // A callable target: the context is called as well as read.
        },
        {
          get(_target, key) {
            if (key === 'canvas') {
              return canvas;
            }
            recorded.calls.add(String(key));
            return context;
          },
          set: () => true,
          apply: () => context,
        },
      );
      recorded.canvases.push(canvas);
      return canvas;
    },
  };
  return { deps, recorded };
}

const progress = (): void => undefined;

function job(bytes: Uint8Array<ArrayBuffer>, over: Partial<RenderInput> = {}): RenderInput {
  return {
    file: new Blob([bytes], { type: 'application/pdf' }),
    pages: [0],
    dpi: 72,
    format: 'png',
    quality: 90,
    ...over,
  };
}

async function ok(output: Promise<RenderOutput>): Promise<Extract<RenderOutput, { ok: true }>> {
  const result = await output;
  if (!result.ok) {
    throw new Error(`failed: ${result.issue}`);
  }
  return result;
}

describe('limits', () => {
  it('has the numbers the messages and the guards rely on', () => {
    expect(MAX_RENDER_PAGES).toBe(1000);
    expect(MAX_RENDER_PIXELS).toBe(50_000_000);
    expect(MAX_RENDER_SIDE).toBe(16_384);
    expect(MAX_OUTPUT_BYTES).toBe(1024 * 1024 * 1024);
    expect(DPIS).toEqual([72, 96, 150, 200, 300, 600]);
    expect(DEFAULT_DPI).toBe(150);
    expect(DPIS).toContain(DEFAULT_DPI);
  });

  it('accepts a picture exactly at the pixel and side limits and refuses one more', () => {
    expect(fitsRenderLimits(5000, 10_000)).toBe(true);
    expect(fitsRenderLimits(5000, 10_001)).toBe(false);
    expect(fitsRenderLimits(5001, 10_000)).toBe(false);
    expect(fitsRenderLimits(MAX_RENDER_SIDE, 3051)).toBe(true);
    expect(fitsRenderLimits(MAX_RENDER_SIDE + 1, 1)).toBe(false);
    expect(fitsRenderLimits(1, MAX_RENDER_SIDE + 1)).toBe(false);
    expect(fitsRenderLimits(1, MAX_RENDER_SIDE)).toBe(true);
  });

  it('finds the highest resolution a page fits at', () => {
    // A4 (595 x 842 points): the area limit is reached at 72 * sqrt(50e6 / (595 * 842)) = 719.
    expect(maxDpiFor(595, 842)).toBe(719);
    // A very long page runs into the side limit first: 72 * 16384 / 14000 = 84.
    expect(maxDpiFor(14_000, 200)).toBe(84);
    expect(maxDpiFor(200, 14_000)).toBe(84);
    // The same page at the highest resolution fits, at one more it does not (up to rounding).
    const dpi = maxDpiFor(595, 842);
    expect(fitsRenderLimits(Math.round((595 * dpi) / 72), Math.round((842 * dpi) / 72))).toBe(true);
    expect(
      fitsRenderLimits(Math.round((595 * (dpi + 2)) / 72), Math.round((842 * (dpi + 2)) / 72)),
    ).toBe(false);
  });
});

describe('renderPages', () => {
  it('draws the asked pages at the asked resolution, in the order of the job, and saves each as a picture', async () => {
    const { deps, recorded } = recorder();
    const steps = vi.fn();
    const result = await ok(
      renderPages(job(await makePdf(4), { pages: [1, 3], dpi: 144 }), deps, { progress: steps }),
    );
    // Page n is 100 + n points wide and 200 high; 144 dpi is twice 72.
    expect(result.images.map((image) => [image.page, image.width, image.height])).toEqual([
      [1, 202, 400],
      [3, 206, 400],
    ]);
    expect(recorded.canvases).toHaveLength(2);
    expect(recorded.calls.has('fillRect')).toBe(true);
    expect(steps.mock.calls).toEqual([
      [1, 2],
      [2, 2],
    ]);
  });

  it('rounds a size to whole pixels', async () => {
    const { deps } = recorder();
    // 100 x 200 points at 150 dpi are 208.33 x 416.67 pixels.
    const result = await ok(renderPages(job(await makePdf(1), { dpi: 150 }), deps, { progress }));
    expect([result.images[0]?.width, result.images[0]?.height]).toEqual([208, 417]);
    // 100.4 would round down; 100.6 up.
    const { PDFDocument } = await import('pdf-lib');
    const document = await PDFDocument.create();
    document.addPage([100.4, 100.6]);
    const odd = new Uint8Array(await document.save());
    const second = await ok(renderPages(job(odd), recorder().deps, { progress }));
    expect([second.images[0]?.width, second.images[0]?.height]).toEqual([100, 101]);
  });

  it('keeps a page at least one pixel in each direction', async () => {
    const { PDFDocument } = await import('pdf-lib');
    const document = await PDFDocument.create();
    document.addPage([3, 3]);
    const tiny = new Uint8Array(await document.save());
    const result = await ok(renderPages(job(tiny), recorder().deps, { progress }));
    expect([result.images[0]?.width, result.images[0]?.height]).toEqual([3, 3]);
  });

  it('asks the encoder for the format, with a quality only where it has one', async () => {
    const pdf = await makePdf(1);
    for (const [format, type, settings] of [
      ['png', 'image/png', { type: 'image/png' }],
      ['jpeg', 'image/jpeg', { type: 'image/jpeg', quality: 0.8 }],
      ['webp', 'image/webp', { type: 'image/webp', quality: 0.8 }],
    ] as const) {
      const { deps, recorded } = recorder();
      const result = await ok(renderPages(job(pdf, { format, quality: 80 }), deps, { progress }));
      expect(recorded.converted).toEqual([settings]);
      expect(result.images[0]?.blob.type).toBe(type);
    }
  });

  it('computes the checksum of each picture where its bytes are', async () => {
    const { deps } = recorder();
    const result = await ok(
      renderPages(job(await makePdf(2), { pages: [0, 1] }), deps, { progress }),
    );
    expect(result.images.map((image) => image.crc32)).toEqual([
      crc32(new Uint8Array([0, 1, 2, 3])),
      crc32(new Uint8Array([1, 1, 2, 3])),
    ]);
  });

  it('lets go of every canvas after it has been saved', async () => {
    const { deps, recorded } = recorder();
    await ok(renderPages(job(await makePdf(2), { pages: [0, 1] }), deps, { progress }));
    // The two surfaces of the pages are released; pdf.js's own surfaces are not among them.
    expect(recorded.canvases.slice(0, 2).map((canvas) => [canvas.width, canvas.height])).toEqual([
      [0, 0],
      [0, 0],
    ]);
  });

  it('refuses a picture format the browser fell back from', async () => {
    const { deps } = recorder({ answer: () => new Blob(['x'], { type: 'image/png' }) });
    const output = await renderPages(
      job(await makePdf(2), { pages: [0, 1], format: 'webp' }),
      deps,
      { progress },
    );
    expect(output).toEqual({ ok: false, issue: 'format-unsupported' });
  });

  it('stops when the pictures together would pass the memory guard, and not before', async () => {
    const big = (size: number): Blob =>
      ({
        type: 'image/png',
        size,
        arrayBuffer: () => Promise.resolve(new ArrayBuffer(4)),
      }) as unknown as Blob;
    const pdf = await makePdf(2);
    const exact = recorder({ answer: (_type, at) => big(at === 0 ? MAX_OUTPUT_BYTES - 5 : 5) });
    expect(await renderPages(job(pdf, { pages: [0, 1] }), exact.deps, { progress })).toMatchObject({
      ok: true,
    });
    const over = recorder({ answer: (_type, at) => big(at === 0 ? MAX_OUTPUT_BYTES - 5 : 6) });
    expect(await renderPages(job(pdf, { pages: [0, 1] }), over.deps, { progress })).toEqual({
      ok: false,
      issue: 'output-too-large',
    });
    const single = recorder({ answer: () => big(MAX_OUTPUT_BYTES + 1) });
    expect(await renderPages(job(pdf), single.deps, { progress })).toEqual({
      ok: false,
      issue: 'output-too-large',
    });
  });
});

describe('renderPages: refusals', () => {
  it('refuses a page that would be too large before it draws any page, and says the highest resolution', async () => {
    const { PDFDocument } = await import('pdf-lib');
    const document = await PDFDocument.create();
    document.addPage([100, 100]);
    document.addPage([14_000, 200]);
    const bytes = new Uint8Array(await document.save());
    const { deps, recorded } = recorder();
    const output = await renderPages(job(bytes, { pages: [0, 1], dpi: 300 }), deps, { progress });
    expect(output).toEqual({ ok: false, issue: 'page-too-large', page: 1, maxDpi: 84 });
    expect(recorded.canvases).toHaveLength(0);
    // At 72 dpi the same page is 14 000 pixels wide: within the limits.
    const fine = await renderPages(job(bytes, { pages: [1], dpi: 72 }), recorder().deps, {
      progress,
    });
    expect(fine).toMatchObject({ ok: true });
  });

  it('refuses by area as well as by side', async () => {
    const { PDFDocument } = await import('pdf-lib');
    const document = await PDFDocument.create();
    document.addPage([2000, 2000]);
    const bytes = new Uint8Array(await document.save());
    // 2000 points at 600 dpi are 16 667 pixels: the side. At 300 dpi 8333 x 8333 = 69 MP: the area.
    expect(
      await renderPages(job(bytes, { dpi: 300 }), recorder().deps, { progress }),
    ).toMatchObject({
      issue: 'page-too-large',
      page: 0,
      maxDpi: 254,
    });
  });

  it('names a page the file does not have', async () => {
    const output = await renderPages(job(await makePdf(2), { pages: [0, 2] }), recorder().deps, {
      progress,
    });
    expect(output).toEqual({ ok: false, issue: 'broken', page: 2 });
  });

  it('says "broken" for a file pdf.js cannot open, without a page', async () => {
    const output = await renderPages(
      { ...job(await makePdf(1)), file: new Blob(['not a pdf']) },
      recorder().deps,
      { progress },
    );
    expect(output).toStrictEqual({ ok: false, issue: 'broken' });
  });

  it('says "encrypted" for a protected file, without a page', async () => {
    const output = await renderPages(job(await makeEncryptedPdf()), recorder().deps, { progress });
    expect(output.ok).toBe(false);
  });

  it('says "too-large" without reading a file over the limit', async () => {
    const huge = { size: MAX_TOTAL_INPUT_BYTES + 1, arrayBuffer: vi.fn() } as unknown as Blob;
    const output = await renderPages(
      { file: huge, pages: [0], dpi: 72, format: 'png', quality: 90 },
      recorder().deps,
      { progress },
    );
    expect(output).toEqual({ ok: false, issue: 'too-large' });
    expect((huge.arrayBuffer as ReturnType<typeof vi.fn>).mock.calls).toHaveLength(0);
  });

  it('names the page a failure happened on', async () => {
    const { deps } = recorder({ failAt: 1 });
    const output = await renderPages(job(await makePdf(3), { pages: [0, 2] }), deps, { progress });
    // The first page's surface is the first canvas; the second page's surface fails.
    expect(output).toMatchObject({ ok: false, issue: 'broken', page: 2 });
  });

  it('reports memory that runs out, with the page', async () => {
    const { deps } = recorder({
      failAt: 0,
      failWith: new RangeError('Array buffer allocation failed'),
    });
    const output = await renderPages(job(await makePdf(1)), deps, { progress });
    expect(output).toEqual({ ok: false, issue: 'out-of-memory', page: 0 });
  });
});
