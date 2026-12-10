import { describe, expect, it, vi } from 'vitest';
import { ImageTooLargeError, MAX_FILE_BYTES, MAX_PIXELS } from '../src/images/limits.ts';
import { inspectPicture, previewPicture, readPicture } from '../src/images/picture.ts';
import type { Raster } from '../src/images/raster.ts';
import { bmp, gif, jpeg, jpegTurned, png, webp } from './image-fixtures.ts';
import { flat, pixelAt } from './raster-helpers.ts';

function blobOf(bytes: Uint8Array<ArrayBuffer>): Blob {
  return new Blob([bytes]);
}

function decoder(raster: Raster): ReturnType<typeof vi.fn<(file: Blob) => Promise<Raster>>> {
  return vi.fn((): Promise<Raster> => Promise.resolve(raster));
}

describe('inspectPicture', () => {
  it('reports the format and the size of each kind of picture', async () => {
    const cases = [
      { file: png(40, 30), format: 'png', width: 40, height: 30 },
      { file: jpeg({ width: 64, height: 48 }), format: 'jpeg', width: 64, height: 48 },
      { file: gif(5, 6), format: 'gif', width: 5, height: 6 },
      { file: bmp(7, 8), format: 'bmp', width: 7, height: 8 },
      { file: webp('lossy', 9, 10), format: 'webp', width: 9, height: 10 },
    ] as const;
    for (const { file, ...expected } of cases) {
      expect(await inspectPicture(blobOf(file))).toEqual({ ok: true, ...expected });
    }
  });

  it('reports a JPEG stored on its side the way it is shown', async () => {
    expect(await inspectPicture(blobOf(jpegTurned(64, 48, 1)))).toMatchObject({
      width: 64,
      height: 48,
    });
    expect(await inspectPicture(blobOf(jpegTurned(64, 48, 6)))).toMatchObject({
      width: 48,
      height: 64,
    });
  });

  it('refuses what is not a picture, a file over the size limit and a picture over the pixel limit', async () => {
    expect(await inspectPicture(new Blob(['not a picture']))).toEqual({
      ok: false,
      issue: 'unsupported',
    });
    expect(await inspectPicture(new Blob([]))).toEqual({ ok: false, issue: 'unsupported' });
    const big = new Blob([new Uint8Array(MAX_FILE_BYTES + 1)]);
    expect(await inspectPicture(big)).toEqual({ ok: false, issue: 'too-large' });
    expect(await inspectPicture(blobOf(png(MAX_PIXELS, 2)))).toEqual({
      ok: false,
      issue: 'too-many-pixels',
    });
  });

  it('names a failure of reading the file', async () => {
    const broken = {
      size: 1,
      slice: (): never => {
        throw new RangeError('Array buffer allocation failed');
      },
    } as unknown as Blob;
    expect(await inspectPicture(broken)).toEqual({ ok: false, issue: 'out-of-memory' });
  });
});

describe('readPicture', () => {
  it('decodes a picture whose header is fine', async () => {
    const raster = flat(2, 2, [1, 2, 3, 255]);
    const decode = decoder(raster);
    const file = blobOf(png(2, 2));
    expect(await readPicture(file, decode)).toEqual({ ok: true, raster });
    expect(decode).toHaveBeenCalledExactlyOnceWith(file);
  });

  it('does not decode what the header refuses', async () => {
    const decode = decoder(flat(1, 1, [0, 0, 0, 255]));
    expect(await readPicture(new Blob(['x']), decode)).toEqual({ ok: false, issue: 'unsupported' });
    expect(decode).not.toHaveBeenCalled();
  });

  it('names what goes wrong while decoding', async () => {
    const tooMany = vi.fn((): Promise<Raster> => Promise.reject(new ImageTooLargeError()));
    expect(await readPicture(blobOf(png(2, 2)), tooMany)).toEqual({
      ok: false,
      issue: 'too-many-pixels',
    });
    const broken = vi.fn((): Promise<Raster> => Promise.reject(new Error('no')));
    expect(await readPicture(blobOf(png(2, 2)), broken)).toEqual({ ok: false, issue: 'failed' });
  });
});

describe('previewPicture', () => {
  it('shrinks a picture to fit the longer side and keeps the size of the whole picture', async () => {
    const raster = flat(40, 20, [10, 20, 30, 255]);
    const result = await previewPicture(blobOf(png(40, 20)), 10, decoder(raster));
    expect(result).toMatchObject({ ok: true, width: 40, height: 20 });
    if (!result.ok) {
      throw new Error('not ok');
    }
    expect(result.raster.width).toBe(10);
    expect(result.raster.height).toBe(5);
    expect(pixelAt(result.raster, 3, 2)).toEqual([10, 20, 30, 255]);
  });

  it('never makes a small picture larger', async () => {
    const raster = flat(4, 3, [9, 9, 9, 255]);
    const result = await previewPicture(blobOf(png(4, 3)), 1024, decoder(raster));
    expect(result).toMatchObject({ ok: true, width: 4, height: 3 });
    if (result.ok) {
      expect(result.raster).toBe(raster);
    }
  });

  it('passes the refusal of the header on', async () => {
    expect(await previewPicture(new Blob(['x']), 10, decoder(flat(1, 1, [0, 0, 0, 255])))).toEqual({
      ok: false,
      issue: 'unsupported',
    });
  });
});
