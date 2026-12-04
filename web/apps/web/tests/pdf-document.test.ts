import { beforeEach, describe, expect, it, vi } from 'vitest';

const pdfjs = vi.hoisted(() => ({
  getDocument: vi.fn(),
  create: vi.fn(),
}));

vi.mock('pdfjs-dist/legacy/build/pdf.mjs', () => ({
  getDocument: pdfjs.getDocument,
  PDFWorker: { create: pdfjs.create },
}));

import {
  closeDocument,
  MAX_IMAGE_PIXELS,
  startDocument,
  type DocumentDeps,
} from '../src/pdf/thumbnails.ts';

interface Options {
  data: Uint8Array;
  worker?: unknown;
  CanvasFactory: new () => {
    create(width: number, height: number): { canvas: unknown; context: unknown };
    reset(
      surface: { canvas: { width: number; height: number } | null },
      width: number,
      height: number,
    ): void;
    destroy(surface: { canvas: { width: number; height: number } | null; context: unknown }): void;
    getNoAlphaContext(canvas: { getContext(id: string): unknown }): unknown;
  };
  FilterFactory: new () => Record<string, () => unknown>;
  [key: string]: unknown;
}

beforeEach(() => {
  pdfjs.getDocument.mockReset();
  pdfjs.create.mockReset();
  pdfjs.getDocument.mockReturnValue({ promise: Promise.resolve(), destroy: vi.fn() });
});

function surface(): { width: number; height: number; getContext: (id: string) => unknown } {
  return { width: 5, height: 6, getContext: (id) => (id === '2d' ? 'context' : null) };
}

describe('startDocument', () => {
  it('opens the bytes with pdf.js set up for a worker: no fonts, wasm or fetches, a size limit on images', () => {
    const data = new Uint8Array([1, 2, 3]);
    const deps: DocumentDeps = { createCanvas: vi.fn() };
    const open = startDocument(data, deps);
    const options = pdfjs.getDocument.mock.calls[0]?.[0] as Options;
    expect(options).toMatchObject({
      data,
      disableFontFace: true,
      useSystemFonts: false,
      useWasm: false,
      disableWorkerRendering: true,
      maxImageSize: MAX_IMAGE_PIXELS,
      verbosity: 0,
    });
    expect(MAX_IMAGE_PIXELS).toBe(64_000_000);
    expect('worker' in options).toBe(false);
    expect(open.parser).toBeUndefined();
    expect(open.task).toBe(pdfjs.getDocument.mock.results[0]?.value);
  });

  it('gives pdf.js the parser worker of the app, as a port', () => {
    const parser = { terminate: vi.fn() };
    pdfjs.create.mockReturnValue('pdf.js worker');
    const open = startDocument(new Uint8Array(), {
      createCanvas: vi.fn(),
      createParserWorker: () => parser,
    });
    expect(pdfjs.create).toHaveBeenCalledExactlyOnceWith({ port: parser, verbosity: 0 });
    expect((pdfjs.getDocument.mock.calls[0]?.[0] as Options).worker).toBe('pdf.js worker');
    expect(open.parser).toBe(parser);
  });

  it('draws on the surfaces of the worker: the canvas factory asks `deps`', () => {
    const made = surface();
    const createCanvas = vi.fn(() => made);
    startDocument(new Uint8Array(), { createCanvas });
    const { CanvasFactory } = pdfjs.getDocument.mock.calls[0]?.[0] as Options;
    const factory = new CanvasFactory();
    const created = factory.create(30, 40);
    expect(createCanvas).toHaveBeenCalledWith(30, 40);
    expect(created).toEqual({ canvas: made, context: 'context' });
    expect(factory.getNoAlphaContext(made)).toBe('context');
    factory.reset(created as { canvas: { width: number; height: number } }, 7, 8);
    expect([made.width, made.height]).toEqual([7, 8]);
    factory.reset({ canvas: null }, 1, 1);
    const gone = { canvas: made, context: 'context' as unknown };
    factory.destroy(gone);
    expect([made.width, made.height, gone.canvas, gone.context]).toEqual([0, 0, null, null]);
    factory.destroy(gone);
  });

  it("answers pdf.js's requests for page filters with nothing, because a worker has no document", () => {
    startDocument(new Uint8Array(), { createCanvas: vi.fn() });
    const { FilterFactory } = pdfjs.getDocument.mock.calls[0]?.[0] as Options;
    const filters = new FilterFactory();
    for (const name of [
      'addFilter',
      'addHCMFilter',
      'addAlphaFilter',
      'addLuminosityFilter',
      'addKnockoutFilter',
      'addHighlightHCMFilter',
      'addSelectionHCMFilter',
      'addSelectionFilter',
    ]) {
      expect((filters[name] as () => unknown)(), name).toBe('none');
    }
    expect(filters['createSelectionStyle']?.()).toBeNull();
    expect(filters['destroy']?.()).toBeUndefined();
  });
});

describe('closeDocument', () => {
  it('destroys the loading task and stops the parser worker', async () => {
    const task = { destroy: vi.fn(() => Promise.resolve()) };
    const parser = { terminate: vi.fn() };
    await closeDocument({ task, parser } as never);
    expect(task.destroy).toHaveBeenCalledTimes(1);
    expect(parser.terminate).toHaveBeenCalledTimes(1);
  });

  it('copes with a document that had no parser worker of its own', async () => {
    const task = { destroy: vi.fn(() => Promise.resolve()) };
    await closeDocument({ task, parser: undefined } as never);
    expect(task.destroy).toHaveBeenCalledTimes(1);
  });
});
