import { describe, expect, it, vi } from 'vitest';
import { ImageTooLargeError, MAX_FILE_BYTES, MAX_PIXELS } from '../../src/images/limits.ts';
import type { Raster } from '../../src/images/raster.ts';
import { AssetError } from '../../src/wasm/load.ts';
import {
  cutFile,
  inspectFile,
  issueOf,
  previewFile,
  type CutDeps,
} from '../../src/tools/image-background/cut.ts';
import {
  DOWNLOAD_BYTES,
  MODEL_SIDE,
  PREVIEW_SIDE,
  STEPS,
} from '../../src/tools/image-background/limits.ts';
import { cutoutName } from '../../src/tools/image-background/names.ts';
import { describeProgress } from '../../src/tools/image-background/progress.ts';
import type { Segmenter } from '../../src/tools/image-background/segmenter.ts';
import type { CutInput } from '../../src/tools/image-background/types.ts';
import { jpeg, png } from '../image-fixtures.ts';
import { pngOf, pngWith } from '../metadata-builders.ts';
import { isClean, readMetadata } from '../metadata-reader.ts';
import { decodePng } from '../png-decode.ts';
import { flat, pixelAt } from '../raster-helpers.ts';

const DIRT = { orientation: 6, gps: true, xmp: true, icc: true, text: true } as const;
const PLANE = MODEL_SIDE * MODEL_SIDE;

function blobOf(bytes: Uint8Array<ArrayBuffer>): Blob {
  return new Blob([bytes]);
}

/** A matte of the model side: 1 left of column 100, 0.5625 up to column 200, 0 after that. */
function threeBands(): Float32Array {
  const matte = new Float32Array(PLANE);
  for (let at = 0; at < PLANE; at += 1) {
    const x = at % MODEL_SIDE;
    matte[at] = x < 100 ? 1 : x < 200 ? 0.5625 : 0;
  }
  return matte;
}

function fakeSegmenter(
  options: { ready?: boolean; matte?: Float32Array; loaded?: readonly number[] } = {},
): { segmenter: Segmenter; load: ReturnType<typeof vi.fn>; run: ReturnType<typeof vi.fn> } {
  let ready = options.ready ?? false;
  const load = vi.fn((onProgress: (loaded: number) => void): Promise<void> => {
    for (const loaded of options.loaded ?? [DOWNLOAD_BYTES]) {
      onProgress(loaded);
    }
    ready = true;
    return Promise.resolve();
  });
  const run = vi.fn((): Promise<Float32Array> => Promise.resolve(options.matte ?? threeBands()));
  return { segmenter: { ready: () => ready, load, run }, load, run };
}

function fakeDeps(
  raster: Raster,
  segmenter: Segmenter,
): {
  deps: CutDeps;
  decode: ReturnType<typeof vi.fn>;
  encode: ReturnType<typeof vi.fn>;
} {
  const decode = vi.fn((): Promise<Raster> => Promise.resolve(raster));
  const encode = vi.fn((shaped: Raster): Promise<Blob> =>
    Promise.resolve(blobOf(pngWith(pngOf(shaped), DIRT))),
  );
  return { deps: { decode, encode, segmenter }, decode, encode };
}

const SOFT: CutInput = { kind: 'cut', file: blobOf(png(320, 4)), settings: { edges: 'soft' } };

describe('issueOf', () => {
  it('names a failed download of the model, and leaves the rest to the image tools', () => {
    expect(issueOf(new AssetError('the file could not be loaded (status 404)'))).toBe(
      'model-unavailable',
    );
    expect(issueOf(new ImageTooLargeError())).toBe('too-many-pixels');
    expect(issueOf(new RangeError('Array buffer allocation failed'))).toBe('out-of-memory');
    expect(issueOf(new Error('boom'))).toBe('failed');
  });
});

describe('inspectFile and previewFile', () => {
  it('report what the picture is, or why it cannot be used', async () => {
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
    expect(await inspectFile({ kind: 'inspect', file: new Blob(['text']) })).toEqual({
      kind: 'inspect',
      ok: false,
      issue: 'unsupported',
    });
    expect(
      await inspectFile({ kind: 'inspect', file: new Blob([new Uint8Array(MAX_FILE_BYTES + 1)]) }),
    ).toMatchObject({ issue: 'too-large' });
    expect(await inspectFile({ kind: 'inspect', file: blobOf(png(MAX_PIXELS, 2)) })).toMatchObject({
      issue: 'too-many-pixels',
    });
  });

  it('draws a smaller copy and says how large the picture is', async () => {
    const raster = flat(40, 20, [1, 2, 3, 255]);
    const { deps } = fakeDeps(raster, fakeSegmenter().segmenter);
    const out = await previewFile(
      { kind: 'preview', file: blobOf(png(40, 20)), maxSide: 10 },
      deps,
    );
    expect(out).toMatchObject({ kind: 'preview', ok: true, width: 40, height: 20 });
    if (out.ok) {
      expect([out.raster.width, out.raster.height]).toEqual([10, 5]);
    }
  });

  it('names what goes wrong', async () => {
    const { deps } = fakeDeps(flat(1, 1, [0, 0, 0, 255]), fakeSegmenter().segmenter);
    expect(
      await previewFile({ kind: 'preview', file: new Blob(['x']), maxSide: 10 }, deps),
    ).toEqual({ kind: 'preview', ok: false, issue: 'unsupported' });
    const failing: CutDeps = {
      ...deps,
      decode: () => Promise.reject(new AssetError('x')),
    };
    // A decoder that throws what only the model throws is still named, so the page never sees a raw error.
    expect(
      await previewFile({ kind: 'preview', file: blobOf(png(2, 2)), maxSide: 10 }, failing),
    ).toEqual({ kind: 'preview', ok: false, issue: 'failed' });
  });

  it('names a failure of making the smaller copy, such as memory running out', async () => {
    const { deps } = fakeDeps(flat(4, 4, [1, 2, 3, 255]), fakeSegmenter().segmenter);
    const broken: Raster = {
      width: 4,
      data: new Uint8ClampedArray(64),
      get height(): number {
        throw new RangeError('Array buffer allocation failed');
      },
    };
    expect(
      await previewFile(
        { kind: 'preview', file: blobOf(png(4, 4)), maxSide: 10 },
        { ...deps, decode: () => Promise.resolve(broken) },
      ),
    ).toEqual({ kind: 'preview', ok: false, issue: 'out-of-memory' });
  });
});

describe('cutFile', () => {
  it('downloads the model the first time, with the bytes as the progress, then cuts and saves', async () => {
    const raster = flat(320, 4, [10, 20, 30, 255]);
    const { segmenter, load, run } = fakeSegmenter({ loaded: [0, 1000, DOWNLOAD_BYTES] });
    const { deps, decode, encode } = fakeDeps(raster, segmenter);
    const progress = vi.fn();
    const out = await cutFile(SOFT, deps, { progress });
    const total = STEPS + DOWNLOAD_BYTES;
    expect(progress.mock.calls).toEqual([
      [1, total],
      [1, total],
      [1001, total],
      [1 + DOWNLOAD_BYTES, total],
      [2 + DOWNLOAD_BYTES, total],
      [3 + DOWNLOAD_BYTES, total],
      [4 + DOWNLOAD_BYTES, total],
    ]);
    expect(load).toHaveBeenCalledTimes(1);
    expect(run).toHaveBeenCalledTimes(1);
    expect(decode).toHaveBeenCalledExactlyOnceWith(SOFT.file);
    expect(encode.mock.calls[0]?.slice(1)).toEqual(['png', 100]);
    expect(out).toMatchObject({ kind: 'cut', ok: true, width: 320, height: 4 });
  });

  it('needs no download once the model is loaded, and says so in the total', async () => {
    const { segmenter, load } = fakeSegmenter({ ready: true });
    const { deps } = fakeDeps(flat(320, 4, [10, 20, 30, 255]), segmenter);
    const progress = vi.fn();
    await cutFile(SOFT, deps, { progress });
    expect(load).not.toHaveBeenCalled();
    expect(progress.mock.calls).toEqual([
      [1, 4],
      [2, 4],
      [3, 4],
      [4, 4],
    ]);
  });

  it('makes the background transparent as the matte says, and gives a PNG without metadata', async () => {
    const { segmenter } = fakeSegmenter({ ready: true });
    const { deps } = fakeDeps(flat(320, 4, [10, 20, 30, 255]), segmenter);
    const out = await cutFile(SOFT, deps, { progress: vi.fn() });
    if (!out.ok) {
      throw new Error('not ok');
    }
    expect(out.blob.type).toBe('image/png');
    const bytes = new Uint8Array(await out.blob.arrayBuffer());
    expect(isClean(readMetadata(bytes))).toBe(true);
    const picture = decodePng(bytes);
    expect([picture.width, picture.height]).toEqual([320, 4]);
    // 1, then 0.5625 (143 of 255), then 0; the colours stay.
    expect(pixelAt(picture, 50, 2)).toEqual([10, 20, 30, 255]);
    expect(pixelAt(picture, 150, 2)[3]).toBe(143);
    expect(pixelAt(picture, 250, 2)[3]).toBe(0);
  });

  it('cuts sharper with sharp edges', async () => {
    const { segmenter } = fakeSegmenter({ ready: true });
    const { deps } = fakeDeps(flat(320, 4, [10, 20, 30, 255]), segmenter);
    const out = await cutFile(
      { kind: 'cut', file: SOFT.file, settings: { edges: 'sharp' } },
      deps,
      { progress: vi.fn() },
    );
    if (!out.ok) {
      throw new Error('not ok');
    }
    const picture = decodePng(new Uint8Array(await out.blob.arrayBuffer()));
    expect(pixelAt(picture, 150, 2)[3]).toBe(191);
  });

  it('stretches the matte the model made, so that the least value is clear and the greatest is solid', async () => {
    const matte = new Float32Array(PLANE).fill(0.1875);
    matte[0] = 0.125;
    matte[1] = 0.375;
    const { segmenter } = fakeSegmenter({ ready: true, matte });
    const { deps } = fakeDeps(flat(320, 320, [1, 1, 1, 255]), segmenter);
    const out = await cutFile(SOFT, deps, { progress: vi.fn() });
    if (!out.ok) {
      throw new Error('not ok');
    }
    const picture = decodePng(new Uint8Array(await out.blob.arrayBuffer()));
    expect(pixelAt(picture, 0, 0)[3]).toBe(0);
    expect(pixelAt(picture, 1, 0)[3]).toBe(255);
    expect(pixelAt(picture, 100, 0)[3]).toBe(64);
  });

  it('gives a smaller copy of the result for the page, at most the preview side', async () => {
    // Wide and low: saving a picture of two megapixels took seconds and showed nothing more.
    const big = flat(2 * PREVIEW_SIDE, 64, [5, 5, 5, 255]);
    const { segmenter } = fakeSegmenter({ ready: true, matte: new Float32Array(PLANE).fill(1) });
    const { deps } = fakeDeps(big, segmenter);
    const out = await cutFile(SOFT, deps, { progress: vi.fn() });
    if (!out.ok) {
      throw new Error('not ok');
    }
    expect([out.width, out.height]).toEqual([2 * PREVIEW_SIDE, 64]);
    expect([out.preview.width, out.preview.height]).toEqual([PREVIEW_SIDE, 32]);
    const small = fakeDeps(flat(320, 4, [5, 5, 5, 255]), fakeSegmenter({ ready: true }).segmenter);
    const outSmall = await cutFile(SOFT, small.deps, { progress: vi.fn() });
    expect(outSmall).toMatchObject({ ok: true, preview: { width: 320, height: 4 } });
  });

  it('does not touch the model for a file the header refuses', async () => {
    const { segmenter, load, run } = fakeSegmenter();
    const { deps, decode } = fakeDeps(flat(1, 1, [0, 0, 0, 255]), segmenter);
    const progress = vi.fn();
    expect(
      await cutFile({ kind: 'cut', file: new Blob(['x']), settings: { edges: 'soft' } }, deps, {
        progress,
      }),
    ).toEqual({ kind: 'cut', ok: false, issue: 'unsupported' });
    expect(decode).not.toHaveBeenCalled();
    expect(load).not.toHaveBeenCalled();
    expect(run).not.toHaveBeenCalled();
    expect(progress).not.toHaveBeenCalled();
  });

  it('names a model that could not be downloaded, and does not run it', async () => {
    const { segmenter, run } = fakeSegmenter();
    const failing: Segmenter = {
      ...segmenter,
      load: () => Promise.reject(new AssetError('the file could not be loaded (status 404)')),
    };
    const { deps, encode } = fakeDeps(flat(320, 4, [1, 1, 1, 255]), failing);
    expect(await cutFile(SOFT, deps, { progress: vi.fn() })).toEqual({
      kind: 'cut',
      ok: false,
      issue: 'model-unavailable',
    });
    expect(run).not.toHaveBeenCalled();
    expect(encode).not.toHaveBeenCalled();
  });

  it('names the other failures: the model, the memory, the encoder, a file the filter cannot read', async () => {
    const raster = flat(320, 4, [1, 1, 1, 255]);
    const run = async (segmenter: Segmenter, deps?: Partial<CutDeps>): Promise<unknown> =>
      cutFile(SOFT, { ...fakeDeps(raster, segmenter).deps, ...deps }, { progress: vi.fn() });
    const ready = fakeSegmenter({ ready: true }).segmenter;
    expect(
      await run({ ...ready, run: () => Promise.reject(new Error('session crashed')) }),
    ).toEqual({ kind: 'cut', ok: false, issue: 'failed' });
    expect(
      await run({
        ...ready,
        run: () => Promise.reject(new RangeError('Array buffer allocation failed')),
      }),
    ).toEqual({ kind: 'cut', ok: false, issue: 'out-of-memory' });
    expect(await run(ready, { encode: () => Promise.reject(new Error('no canvas')) })).toEqual({
      kind: 'cut',
      ok: false,
      issue: 'failed',
    });
    expect(await run(ready, { encode: () => Promise.resolve(new Blob(['not a png'])) })).toEqual({
      kind: 'cut',
      ok: false,
      issue: 'failed',
    });
    expect(await run(ready, { decode: () => Promise.reject(new ImageTooLargeError()) })).toEqual({
      kind: 'cut',
      ok: false,
      issue: 'too-many-pixels',
    });
  });
});

describe('cutoutName', () => {
  it('names the result after the original, always as a PNG', () => {
    expect(cutoutName('photo.jpg')).toBe('photo_cutout.png');
    expect(cutoutName('photo.PNG')).toBe('photo_cutout.png');
    expect(cutoutName('holiday.2024.webp')).toBe('holiday.2024_cutout.png');
    expect(cutoutName('no-extension')).toBe('no-extension_cutout.png');
    expect(cutoutName('...')).toBe('document_cutout.png');
    expect(cutoutName('a/b\\c:d.gif')).toBe('a_b_c_d_cutout.png');
  });
});

describe('describeProgress', () => {
  it('reads the bytes of the download while the total is larger than the steps', () => {
    const total = STEPS + DOWNLOAD_BYTES;
    expect(describeProgress(1, total)).toEqual({
      phase: 'download',
      loaded: 0,
      of: DOWNLOAD_BYTES,
    });
    expect(describeProgress(1 + 1234, total)).toEqual({
      phase: 'download',
      loaded: 1234,
      of: DOWNLOAD_BYTES,
    });
    expect(describeProgress(DOWNLOAD_BYTES, total)).toEqual({
      phase: 'download',
      loaded: DOWNLOAD_BYTES - 1,
      of: DOWNLOAD_BYTES,
    });
  });

  it('goes through the steps once the download is complete', () => {
    const total = STEPS + DOWNLOAD_BYTES;
    expect(describeProgress(1 + DOWNLOAD_BYTES, total)).toEqual({ phase: 'finding' });
    expect(describeProgress(2 + DOWNLOAD_BYTES, total)).toEqual({ phase: 'cutting' });
    expect(describeProgress(3 + DOWNLOAD_BYTES, total)).toEqual({ phase: 'saving' });
    expect(describeProgress(4 + DOWNLOAD_BYTES, total)).toEqual({ phase: 'done' });
  });

  it('reads the steps of a job without a download', () => {
    expect(describeProgress(1, 4)).toEqual({ phase: 'finding' });
    expect(describeProgress(2, 4)).toEqual({ phase: 'cutting' });
    expect(describeProgress(3, 4)).toEqual({ phase: 'saving' });
    expect(describeProgress(4, 4)).toEqual({ phase: 'done' });
  });
});
