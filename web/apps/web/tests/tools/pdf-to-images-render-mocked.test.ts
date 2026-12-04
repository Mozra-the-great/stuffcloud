import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { RenderCanvas } from '../../src/tools/pdf-to-images/render.ts';

/** What pdf.js does with the pages, scripted: the calls the renderer makes are what is checked here. */

const getDocument = vi.fn<(options: unknown) => unknown>();
vi.mock('pdfjs-dist/legacy/build/pdf.mjs', () => ({
  PDFWorker: { create: () => ({}) },
  getDocument: (options: unknown) => getDocument(options),
}));

const { renderPages } = await import('../../src/tools/pdf-to-images/render.ts');

interface RenderArgs {
  readonly canvasContext: unknown;
  readonly canvas: unknown;
  readonly viewport: { readonly scale: number | undefined; readonly width: number };
  readonly background: unknown;
}

interface Script {
  readonly renderFails?: ReadonlySet<number>;
  readonly getPageFails?: ReadonlySet<number>;
}

function pdf(script: Script = {}): {
  readonly destroy: ReturnType<typeof vi.fn>;
  readonly cleanup: ReturnType<typeof vi.fn>;
  readonly render: ReturnType<typeof vi.fn<(args: RenderArgs) => { promise: Promise<void> }>>;
  readonly getViewport: ReturnType<typeof vi.fn<(options: { scale?: number }) => unknown>>;
  readonly getPage: ReturnType<typeof vi.fn<(number: number) => Promise<unknown>>>;
} {
  const destroy = vi.fn(() => Promise.resolve());
  const cleanup = vi.fn();
  const render = vi.fn<(args: RenderArgs) => { promise: Promise<void> }>(() => ({
    promise: Promise.resolve(),
  }));
  const getViewport = vi.fn<(options: { scale?: number }) => unknown>(({ scale }) => ({
    scale,
    width: 100 * (scale ?? Number.NaN),
    height: 200 * (scale ?? Number.NaN),
  }));
  const getPage = vi.fn<(number: number) => Promise<unknown>>((number) => {
    if (script.getPageFails?.has(number - 1) === true) {
      return Promise.reject(new Error('Invalid page request.'));
    }
    return Promise.resolve({
      getViewport,
      cleanup,
      render: (args: RenderArgs) =>
        script.renderFails?.has(number - 1) === true
          ? { promise: Promise.reject(new Error('cannot draw')) }
          : render(args),
    });
  });
  getDocument.mockReturnValue({ promise: Promise.resolve({ numPages: 5, getPage }), destroy });
  return { destroy, cleanup, render, getViewport, getPage };
}

const canvases: RenderCanvas[] = [];

const deps = {
  createCanvas(width: number, height: number): RenderCanvas {
    const canvas: RenderCanvas = {
      width,
      height,
      getContext: () => ({ kind: 'context' }),
      convertToBlob: ({ type }) => Promise.resolve(new Blob([new Uint8Array([1, 2, 3])], { type })),
    };
    canvases.push(canvas);
    return canvas;
  },
};

const job = {
  file: new Blob(['x']),
  pages: [0, 3],
  dpi: 150,
  format: 'png',
  quality: 90,
} as const;
const progress = (): void => undefined;

beforeEach(() => {
  getDocument.mockReset();
  canvases.length = 0;
});

describe('renderPages: what it asks of pdf.js', () => {
  it('measures every page at the resolution first, draws it on white at the same scale, and lets go of each page twice', async () => {
    const fake = pdf();
    const output = await renderPages(job, deps, { progress });
    expect(output).toMatchObject({ ok: true });
    const scale = 150 / 72;
    // The first pass asks for the size, the second for what is drawn: pages 1 and 4 each time.
    expect(fake.getPage.mock.calls.map(([page]) => page)).toEqual([1, 4, 1, 4]);
    expect(fake.getViewport.mock.calls.filter(([options]) => options.scale === scale)).toHaveLength(
      4,
    );
    expect(fake.cleanup).toHaveBeenCalledTimes(4);
    const drawn = fake.render.mock.calls.map(([args]) => args);
    expect(drawn).toHaveLength(2);
    for (const [at, args] of drawn.entries()) {
      expect(args.background).toBe('rgb(255,255,255)');
      expect(args.viewport.scale).toBeCloseTo(scale, 10);
      expect(args.canvasContext).toEqual({ kind: 'context' });
      expect(args.canvas).toBe(canvases[at]);
    }
  });

  it('lets go of the document whatever happens', async () => {
    const fake = pdf();
    await renderPages(job, deps, { progress });
    expect(fake.destroy).toHaveBeenCalledTimes(1);
    const failing = pdf({ renderFails: new Set([0]) });
    await renderPages(job, deps, { progress });
    expect(failing.destroy).toHaveBeenCalledTimes(1);
  });
});

describe('renderPages: where a failure is', () => {
  it('names no page for a file that cannot be opened', async () => {
    getDocument.mockReturnValue({
      promise: Promise.reject(new Error('Invalid PDF structure.')),
      destroy: vi.fn(() => Promise.resolve()),
    });
    expect(await renderPages(job, deps, { progress })).toStrictEqual({
      ok: false,
      issue: 'broken',
    });
  });

  it('names the page that cannot be drawn', async () => {
    pdf({ renderFails: new Set([3]) });
    expect(await renderPages(job, deps, { progress })).toStrictEqual({
      ok: false,
      issue: 'broken',
      page: 3,
    });
  });

  it('names the page that the file does not have', async () => {
    pdf({ getPageFails: new Set([3]) });
    expect(await renderPages(job, deps, { progress })).toStrictEqual({
      ok: false,
      issue: 'broken',
      page: 3,
    });
  });
});
