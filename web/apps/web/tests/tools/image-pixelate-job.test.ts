import { beforeEach, describe, expect, it, vi } from 'vitest';
import { ImageTooLargeError, MAX_FILE_BYTES, MAX_PIXELS } from '../../src/images/limits.ts';
import type { Raster } from '../../src/images/raster.ts';
import {
  inspectFile,
  issueOf,
  OutputTooLargeError,
  renderFile,
  saveFile,
  type PixelDeps,
} from '../../src/tools/image-pixelate/job.ts';
import { pixelName } from '../../src/tools/image-pixelate/names.ts';
import { enlarge, renderGrid } from '../../src/tools/image-pixelate/pixelate.ts';
import type { PixelSettings } from '../../src/tools/image-pixelate/types.ts';
import { jpeg, png } from '../image-fixtures.ts';
import { pngOf, pngWith } from '../metadata-builders.ts';
import { isClean, readMetadata } from '../metadata-reader.ts';
import { decodePng } from '../png-decode.ts';
import { flat, numbered, rows } from '../raster-helpers.ts';

const SETTINGS: PixelSettings = { columns: 4, colours: 4, dither: 'ordered', scale: 2 };
const DIRT = { orientation: 6, gps: true, xmp: true, icc: true, text: true } as const;

function blobOf(bytes: Uint8Array<ArrayBuffer>): Blob {
  return new Blob([bytes]);
}

/** Decoding gives `raster`; the browser's PNG encoder writes the pixels and, as some do, metadata of its own. */
function fakeDeps(raster: Raster): {
  deps: PixelDeps;
  decode: ReturnType<typeof vi.fn>;
  encode: ReturnType<typeof vi.fn>;
} {
  const decode = vi.fn((): Promise<Raster> => Promise.resolve(raster));
  const encode = vi.fn((shaped: Raster): Promise<Blob> =>
    Promise.resolve(blobOf(pngWith(pngOf(shaped), DIRT))),
  );
  return { deps: { decode, encode }, decode, encode };
}

beforeEach(() => {
  vi.restoreAllMocks();
});

describe('issueOf', () => {
  it('names what the visitor can do something about', () => {
    expect(issueOf(new OutputTooLargeError())).toBe('output-too-large');
    expect(issueOf(new ImageTooLargeError())).toBe('too-many-pixels');
    expect(issueOf(new RangeError('Array buffer allocation failed'))).toBe('out-of-memory');
    expect(issueOf(new Error('boom'))).toBe('failed');
    expect(new OutputTooLargeError().name).toBe('OutputTooLargeError');
    expect(new OutputTooLargeError().message).toMatch(/too many pixels/);
  });
});

describe('inspectFile', () => {
  it('reports what the picture is', async () => {
    expect(await inspectFile({ kind: 'inspect', file: blobOf(png(40, 30)) })).toEqual({
      kind: 'inspect',
      ok: true,
      format: 'png',
      width: 40,
      height: 30,
    });
    expect(
      await inspectFile({ kind: 'inspect', file: blobOf(jpeg({ width: 8, height: 6 })) }),
    ).toMatchObject({ ok: true, format: 'jpeg' });
  });

  it('says why a file cannot be used', async () => {
    const issue = async (file: Blob): Promise<unknown> => inspectFile({ kind: 'inspect', file });
    expect(await issue(new Blob(['text']))).toEqual({
      kind: 'inspect',
      ok: false,
      issue: 'unsupported',
    });
    expect(await issue(new Blob([new Uint8Array(MAX_FILE_BYTES + 1)]))).toMatchObject({
      issue: 'too-large',
    });
    expect(await issue(blobOf(png(MAX_PIXELS, 2)))).toMatchObject({ issue: 'too-many-pixels' });
  });
});

describe('renderFile', () => {
  it('gives the grid of cells and the number of colours', async () => {
    const raster = numbered(8, 8);
    const { deps, decode, encode } = fakeDeps(raster);
    const file = blobOf(png(8, 8));
    const out = await renderFile({ kind: 'render', file, settings: SETTINGS }, deps);
    const expected = renderGrid(raster, SETTINGS);
    expect(out).toEqual({ kind: 'render', ok: true, ...expected });
    expect(decode).toHaveBeenCalledExactlyOnceWith(file);
    expect(encode).not.toHaveBeenCalled();
  });

  it('does not decode what the header refuses', async () => {
    const { deps, decode } = fakeDeps(flat(1, 1, [0, 0, 0, 255]));
    expect(
      await renderFile({ kind: 'render', file: new Blob(['x']), settings: SETTINGS }, deps),
    ).toEqual({ kind: 'render', ok: false, issue: 'unsupported' });
    expect(decode).not.toHaveBeenCalled();
  });

  it('names a failure of the decoder', async () => {
    const decode = vi.fn((): Promise<Raster> => Promise.reject(new ImageTooLargeError()));
    const out = await renderFile(
      { kind: 'render', file: blobOf(png(2, 2)), settings: SETTINGS },
      { decode, encode: vi.fn() },
    );
    expect(out).toEqual({ kind: 'render', ok: false, issue: 'too-many-pixels' });
  });

  it('names a failure of the filter itself, such as memory running out while it makes the grid', async () => {
    const { deps } = fakeDeps(flat(4, 4, [1, 2, 3, 255]));
    const settings: PixelSettings = {
      ...SETTINGS,
      get columns(): number {
        throw new RangeError('Array buffer allocation failed');
      },
    };
    expect(await renderFile({ kind: 'render', file: blobOf(png(4, 4)), settings }, deps)).toEqual({
      kind: 'render',
      ok: false,
      issue: 'out-of-memory',
    });
  });
});

describe('saveFile', () => {
  it('saves the enlarged grid as a PNG, in three steps, without any metadata', async () => {
    const raster = numbered(8, 8);
    const { deps, encode } = fakeDeps(raster);
    const progress = vi.fn();
    const out = await saveFile(
      { kind: 'save', file: blobOf(png(8, 8)), settings: SETTINGS },
      deps,
      { progress },
    );
    expect(out).toMatchObject({ kind: 'save', ok: true, width: 8, height: 8 });
    if (!out.ok) {
      throw new Error('not ok');
    }
    const { grid, colours } = renderGrid(raster, SETTINGS);
    expect(out.colours).toBe(colours);
    expect(out.blob.type).toBe('image/png');
    const bytes = new Uint8Array(await out.blob.arrayBuffer());
    expect(isClean(readMetadata(bytes))).toBe(true);
    expect(rows(decodePng(bytes))).toEqual(rows(enlarge(grid, 2, 8, 8)));
    expect(encode.mock.calls[0]?.slice(1)).toEqual(['png', 100]);
    expect(progress.mock.calls).toEqual([
      [1, 3],
      [2, 3],
      [3, 3],
    ]);
  });

  it('makes the size of the picture for "original" and the size of the grid for scale 1', async () => {
    const raster = numbered(10, 6);
    const original = await saveFile(
      {
        kind: 'save',
        file: blobOf(png(10, 6)),
        settings: { ...SETTINGS, columns: 5, scale: 'original' },
      },
      fakeDeps(raster).deps,
      { progress: vi.fn() },
    );
    expect(original).toMatchObject({ ok: true, width: 10, height: 6 });
    const small = await saveFile(
      { kind: 'save', file: blobOf(png(10, 6)), settings: { ...SETTINGS, columns: 5, scale: 1 } },
      fakeDeps(raster).deps,
      { progress: vi.fn() },
    );
    expect(small).toMatchObject({ ok: true, width: 5, height: 3 });
  });

  it('refuses a result that would have too many pixels, before it makes it', async () => {
    const raster = flat(1000, 1000, [1, 2, 3, 255]);
    const { deps, encode } = fakeDeps(raster);
    const progress = vi.fn();
    const out = await saveFile(
      {
        kind: 'save',
        file: blobOf(png(1000, 1000)),
        settings: { columns: 512, colours: 0, dither: 'none', scale: 16 },
      },
      deps,
      { progress },
    );
    expect(out).toEqual({ kind: 'save', ok: false, issue: 'output-too-large' });
    expect(encode).not.toHaveBeenCalled();
    expect(progress).not.toHaveBeenCalled();
  });

  it('passes the refusal of the header on', async () => {
    const { deps } = fakeDeps(flat(1, 1, [0, 0, 0, 255]));
    expect(
      await saveFile({ kind: 'save', file: new Blob(['x']), settings: SETTINGS }, deps, {
        progress: vi.fn(),
      }),
    ).toEqual({ kind: 'save', ok: false, issue: 'unsupported' });
  });

  it('names a failure of the encoder, and a file the filter cannot read', async () => {
    const raster = flat(4, 4, [1, 2, 3, 255]);
    const failing: PixelDeps = {
      decode: () => Promise.resolve(raster),
      encode: () => Promise.reject(new RangeError('Array buffer allocation failed')),
    };
    const input = { kind: 'save', file: blobOf(png(4, 4)), settings: SETTINGS } as const;
    expect(await saveFile(input, failing, { progress: vi.fn() })).toEqual({
      kind: 'save',
      ok: false,
      issue: 'out-of-memory',
    });
    const garbage: PixelDeps = {
      decode: () => Promise.resolve(raster),
      encode: () => Promise.resolve(new Blob(['not a png'])),
    };
    expect(await saveFile(input, garbage, { progress: vi.fn() })).toEqual({
      kind: 'save',
      ok: false,
      issue: 'failed',
    });
  });
});

describe('pixelName', () => {
  it('names the result after the original, always as a PNG', () => {
    expect(pixelName('photo.jpg')).toBe('photo_pixel.png');
    expect(pixelName('photo.PNG')).toBe('photo_pixel.png');
    expect(pixelName('holiday.2024.webp')).toBe('holiday.2024_pixel.png');
    expect(pixelName('no-extension')).toBe('no-extension_pixel.png');
    expect(pixelName('...')).toBe('document_pixel.png');
    expect(pixelName('a/b\\c:d.gif')).toBe('a_b_c_d_pixel.png');
  });
});
